//! SMS never uses Store receipts, Recent, the outbox or clipboard text sharing.
use super::*;
use crate::{
    actions::ClipboardInput,
    sms::{self, Target},
    ui::notifications::{Notice, escape},
};

impl Core {
    pub(super) fn sms_receive_policy(&self, device: &Id) -> Vec<PeerSetting> {
        self.store
            .pair_settings
            .lock()
            .expect("pair settings")
            .get(device)
            .into_iter()
            .flatten()
            .filter(|f| f.key == format!("{device}/{}/sms", self.identity.device_id))
            .cloned()
            .collect()
    }
    async fn copy_sms_text(
        &self,
        text: String,
        received_at: Option<u64>,
        authority: Option<(ActionScope, ActionOrigin)>,
        store: &Store,
    ) -> Result<bool> {
        // Every SMS copy is sensitive, even when conservative detection cannot
        // identify a code. Reuse the same markers, sharing guard and expiry.
        let input = ClipboardInput::SecretText(sms::SecretText(text, received_at.is_some()));
        let token = self.clipboard.token();
        let source = authority
            .as_ref()
            .map(|(_, origin)| origin.device.clone())
            .unwrap_or_else(|| self.identity.device_id.clone());
        let operation = ClipboardOperation {
            sensitive: true,
            history: None,
            history_id: None,
            token,
            id: Id::new(crate::random_hex(16))?,
            source: source.clone(),
            key: received_at.map(|hlc| clipboard_actor::Key { hlc, source }),
            created_at: received_at.unwrap_or_else(crate::now_ms),
            payload: Some(Arc::new(clipboard_actor::Payload::Input(input.clone()))),
            hashes: Vec::new(),
            content: None,
            offer: None,
            received: true,
            legacy: false,
            file_group: None,
            restore: false,
            repair: false,
            observation: None,
        };
        let policy = authority
            .as_ref()
            .map(|(_, origin)| self.sms_receive_policy(&origin.device))
            .unwrap_or_default();
        let (reply, _) = tokio::sync::oneshot::channel();
        Ok(self
            .clipboard
            .submit(
                operation,
                clipboard_driver::Request {
                    sms: true,
                    input,
                    claim: None,
                    store: store.clone(),
                    authority,
                    kind: None,
                    policy,
                    reply,
                },
            )
            .await?
            .applied)
    }
    pub(super) fn remember_sms(
        &self,
        store: &Store,
        scope: &ActionScope,
        origin: &ActionOrigin,
        target: Target,
        message: Sms,
    ) -> Option<bool> {
        let mut state = self.sms.lock().expect("SMS");
        // Unpair cancels the scope and purges under this same mutex.
        if !scope.allows(origin) || !self.connection_current(store, &target.device) {
            return None;
        }
        Some(state.remember(target, message))
    }
    pub(super) async fn receive_sms(
        &self,
        store: &Store,
        device: &Id,
        mut message: Sms,
        scope: Option<&ActionScope>,
        tx: &mpsc::Sender<Message>,
    ) -> Result<()> {
        let _gate = self.sms_gate.lock().await;
        let Some(scope) = scope else {
            return Ok(());
        };
        let origin = ActionOrigin::captured(store, device);
        if !scope.allows(&origin) || !self.connection_current(store, device) {
            return Ok(());
        }
        let message_id = message.transfer_id.clone();
        // Where a message was lost, for the journal: never its sender or text.
        let trace = |stage: String| {
            eprintln!("pneud: SMS {} {stage}", &message_id.as_str()[..8]);
        };
        if !self.pair_allows(device, device, &self.identity.device_id, "sms") {
            trace("refused: receiving SMS from this phone is off".into());
            tx.send(nack(message.transfer_id, NackCode::UnsupportedKind))
                .await?;
            return Ok(());
        }
        let target = Target {
            device: device.clone(),
            id: message.transfer_id.clone(),
        };
        let delay = crate::now_ms().saturating_sub(message.received_at);
        if !sms::fresh(message.received_at, crate::now_ms()) {
            trace(format!(
                "dropped: reached this computer {delay} ms after the phone"
            ));
            tx.send(Message::Ack(Ack {
                transfer_id: message.transfer_id,
                deduplicated: true,
            }))
            .await?;
            return Ok(());
        }
        message.sender = sms::clean(&message.sender)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        message.text = sms::clean(&message.text);
        let Some(remembered) =
            self.remember_sms(store, scope, &origin, target.clone(), message.clone())
        else {
            return Ok(());
        };
        if !remembered {
            trace("received again; already handled".into());
            tx.send(Message::Ack(Ack {
                transfer_id: message.transfer_id,
                deduplicated: true,
            }))
            .await?;
            return Ok(());
        }
        let code = sms::detect(&message.text);
        trace(format!(
            "reached this computer {delay} ms after the phone; {}",
            if code.is_some() {
                "code found"
            } else {
                "no code recognized"
            }
        ));
        if let Some(code) = &code {
            self.record_agent_code(store, scope, &origin, device, code, &message.sender);
        }
        let mut copied = false;
        let mut failed = false;
        if let Some(code) = &code {
            if self.config().copy_sms_codes && !self.actions.screen_locked().await {
                match self
                    .copy_sms_text(
                        code.value.clone(),
                        Some(message.received_at),
                        Some((scope.clone(), origin.clone())),
                        store,
                    )
                    .await
                {
                    Ok(applied) => copied = applied,
                    Err(_) => failed = true,
                }
            }
        }
        if !scope.allows(&origin)
            || !self.pair_allows(device, device, &self.identity.device_id, "sms")
        {
            return Ok(());
        }
        let source = self.arrival_source(device);
        let mut notice = Notice::new(if copied {
            format!("Code copied from {}", message.sender)
        } else if failed {
            format!("Couldn't copy code from {}", message.sender)
        } else {
            message.sender.clone()
        });
        notice.body = escape(&sms::preview(&sms::masked(&message.text, code.as_ref())));
        notice.sms_target = Some(target.clone());
        if code.is_some() {
            notice.actions.push(("sms-code", "Copy Code"));
        }
        notice.actions.push(("sms-text", "Copy Text"));
        let mut replaces = 0;
        if code.is_none() {
            let mut state = self.sms.lock().expect("SMS");
            let burst = state
                .bursts
                .entry(device.clone())
                .or_insert_with(|| sms::Burst {
                    started: std::time::Instant::now(),
                    count: 0,
                    senders: Default::default(),
                    notification: 0,
                });
            if burst.started.elapsed() >= std::time::Duration::from_secs(10) {
                *burst = sms::Burst {
                    started: std::time::Instant::now(),
                    count: 0,
                    senders: Default::default(),
                    notification: 0,
                };
            }
            burst.count += 1;
            if burst.senders.len() < 3 {
                burst.senders.insert(message.sender.clone());
            }
            if burst.count > 3 {
                notice = Notice::new(format!("{} more SMS", burst.count));
                notice.sms_target = Some(target.clone());
                let names = burst
                    .senders
                    .iter()
                    .take(2)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ");
                notice.body = escape(&format!(
                    "From {names}{}",
                    if burst.senders.len() > 2 {
                        " and others".to_owned()
                    } else {
                        String::new()
                    }
                ));
                replaces = burst.notification;
            }
        }
        if self
            .ui_snapshot()
            .devices
            .iter()
            .filter(|d| d.role == "phone")
            .count()
            > 1
        {
            notice
                .summary
                .push_str(&format!(" · {}", sms::clean(&source.name)));
        }
        if let Ok(id) = self.actions.notify_sms(notice, replaces).await {
            if code.is_none() {
                if let Some(burst) = self.sms.lock().expect("SMS").bursts.get_mut(device) {
                    if burst.count > 3 {
                        burst.notification = id;
                    }
                }
            }
        }
        tx.send(Message::Ack(Ack {
            transfer_id: message.transfer_id,
            deduplicated: false,
        }))
        .await?;
        Ok(())
    }
    /// Keep a detected code for `pneud sms-code`, independent of screen lock,
    /// clipboard and notification settings. RAM only; purged with SMS memory.
    fn record_agent_code(
        &self,
        store: &Store,
        scope: &ActionScope,
        origin: &ActionOrigin,
        device: &Id,
        code: &sms::Code,
        sender: &str,
    ) {
        if !self.pair_allows(device, device, &self.identity.device_id, "sms") {
            return;
        }
        {
            let mut state = self.sms.lock().expect("SMS");
            // Unpair, setup removal and turning the setting off purge under
            // this same mutex, after cancelling the scope or publishing config.
            if !scope.allows(origin)
                || !self.connection_current(store, device)
                || !self.config.borrow().agent_sms_codes
            {
                return;
            }
            state.record_agent_code(sms::AgentCode {
                device: device.clone(),
                code: code.value.clone(),
                sender: sender.to_owned(),
                arrived_at: crate::now_ms(),
            });
        }
        self.agent_waiters.arrived.notify_waiters();
        let state = Arc::downgrade(&self.sms);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(sms::AGENT_CODE_TTL_MS + 1_000)).await;
            if let Some(state) = state.upgrade() {
                state
                    .lock()
                    .expect("SMS")
                    .prune_agent_codes(crate::now_ms());
            }
        });
    }
    /// `pneud sms-code`: the newest code that reached this daemon at or after
    /// `since`, waiting up to `wait` for one. Holds no lock while waiting.
    pub async fn agent_sms_code(
        &self,
        since: u64,
        wait: Duration,
        sender: Option<String>,
    ) -> Result<sms::AgentCodeReply> {
        // Take a waiter slot only once this request actually has to wait.
        let mut slot = None;
        let deadline = tokio::time::Instant::now() + wait;
        let mut config = self.config.subscribe();
        loop {
            let arrived = self.agent_waiters.arrived.notified();
            tokio::pin!(arrived);
            arrived.as_mut().enable();
            let enabled = config.borrow_and_update().agent_sms_codes;
            if !enabled {
                return Ok(sms::AgentCodeReply::Off);
            }
            let found =
                self.sms
                    .lock()
                    .expect("SMS")
                    .agent_code(since, sender.as_deref(), crate::now_ms());
            if let Some((code, count)) = found {
                return Ok(sms::AgentCodeReply::Code(code, count));
            }
            let timeout = || {
                let state = self.sms.lock().expect("SMS");
                let arrived = state
                    .messages
                    .iter()
                    .filter(|(_, m)| m.received_at >= since);
                Ok(sms::AgentCodeReply::Timeout(arrived.count()))
            };
            if tokio::time::Instant::now() >= deadline {
                return timeout();
            }
            if slot.is_none() {
                slot = Some(
                    self.agent_waiters
                        .enter()
                        .context("too many sms-code requests are already waiting")?,
                );
            }
            tokio::select! {
                _ = &mut arrived => {}
                changed = config.changed() => changed.context("configuration closed")?,
                _ = tokio::time::sleep_until(deadline) => return timeout(),
                _ = self.wait_shutdown() => bail!("pneud is shutting down"),
            }
        }
    }
    /// Notification targets are opaque IDs into this daemon's bounded RAM map.
    /// A cold/stale action cannot recover SMS content from notification history.
    pub(crate) async fn copy_sms(&self, target: Target, code_only: bool) {
        let scope = self
            .action_scope
            .lock()
            .expect("actions")
            .get(&target.device)
            .cloned();
        let Some(scope) = scope.filter(|scope| !*scope.cancelled.borrow()) else {
            return;
        };
        let message = self
            .sms
            .lock()
            .expect("SMS")
            .messages
            .iter()
            .find(|(old, _)| old == &target)
            .map(|(_, m)| m.clone());
        let Some(message) = message else {
            return;
        };
        if !self.pair_allows(
            &target.device,
            &target.device,
            &self.identity.device_id,
            "sms",
        ) {
            return;
        }
        let code = sms::detect(&message.text);
        let text = if code_only {
            let Some(code) = &code else {
                return;
            };
            code.value.clone()
        } else {
            message.text
        };
        if self
            .copy_sms_text(
                text,
                None,
                Some((scope, ActionOrigin::captured(&self.store, &target.device))),
                &self.store,
            )
            .await
            .is_err()
        {
            let _ = self
                .actions
                .notify_sms(Notice::new("Couldn't copy to clipboard"), 0)
                .await;
        }
    }
}
