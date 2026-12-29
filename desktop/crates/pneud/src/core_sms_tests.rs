// Included in core::tests to reuse its isolated fixture, never the OS session.
#[derive(Default)]
struct SmsActions {
    notices:Mutex<Vec<crate::ui::notifications::Notice>>,
    clipboard:Mutex<Vec<(String,bool)>>,
    locked:AtomicBool,
    fail:AtomicBool,
    drains:AtomicU64,
    block_prepare:AtomicBool,
    prepare_entered:tokio::sync::Notify,
    prepare_release:tokio::sync::Notify,
}
#[async_trait::async_trait]
impl PcActions for SmsActions {
    async fn drain_clipboard(&self) {self.drains.fetch_add(1,Ordering::SeqCst);}
    async fn screen_locked(&self)->bool {self.locked.load(Ordering::SeqCst)}
    async fn notify_sms(&self,n:crate::ui::notifications::Notice,_:u32)->Result<u32> {
        let mut notices=self.notices.lock().unwrap();notices.push(n);Ok(notices.len() as u32)
    }
    async fn clipboard_text(&self,_:&str)->Result<()> {Ok(())}
    async fn prepare_clipboard(&self,input:crate::actions::ClipboardInput,_:u128)->Result<crate::actions::PreparedClipboard> {
        if self.block_prepare.load(Ordering::SeqCst) {
            self.prepare_entered.notify_one();
            self.prepare_release.notified().await;
        }
        crate::actions::PreparedClipboard::immediate(input)
    }
    async fn install_clipboard(&self,prepared:&mut crate::actions::PreparedClipboard)->Result<()> {
        ensure!(!self.fail.load(Ordering::SeqCst),"injected write failure");
        match prepared.input() {
            crate::actions::ClipboardInput::SecretText(t)=>self.clipboard.lock().unwrap().push((t.0.clone(),true)),
            crate::actions::ClipboardInput::Text(t)=>self.clipboard.lock().unwrap().push((t.clone(),false)),
            _=>bail!("unexpected test input"),
        }
        Ok(())
    }
    async fn clipboard_image(&self,_:&std::path::Path,_:&str)->Result<()> {Ok(())}
    async fn notify(&self,_:&std::path::Path,_:&str)->Result<()> {Ok(())}
    async fn open(&self,_:&std::path::Path)->Result<()> {Ok(())}
}
fn sms_message(text:&str)->Sms {Sms {
    transfer_id:Id::new(crate::random_hex(16)).unwrap(),sender:"BancoEstado".into(),text:text.into(),received_at:crate::now_ms(),
}}
#[tokio::test]
async fn setup_removal_purges_sms_memory_and_revokes_notification_actions()->Result<()> {
    let actions=Arc::new(SmsActions::default());
    let (_dir,core,device)=fixture(actions.clone()).await?;
    let (tx,mut rx)=mpsc::channel(10);
    let message=sms_message("OTP 482913");
    let target=crate::sms::Target{device:device.clone(),id:message.transfer_id.clone()};
    core.receive_test(&core.store,&device,Message::Sms(message),&mut None,&tx).await?;
    rx.recv().await;
    assert_eq!(core.sms.lock().unwrap().messages.len(),1);
    let copies=actions.clipboard.lock().unwrap().len();
    let guard=core.pairing_gate.clone().lock_owned().await;
    let mut delta=crate::store::members::SetupDelta::default();delta.removed=vec![device];
    core.setup_publish(guard,None,None)(delta);
    assert!(core.sms.lock().unwrap().messages.is_empty());
    core.copy_sms(target,true).await;
    assert_eq!(actions.clipboard.lock().unwrap().len(),copies);
    core.shutdown_actions().await
}
#[tokio::test]
async fn setup_removal_takes_sms_lock_before_sessions() -> Result<()> {
    // SMS intake holds `sms` and then reads `sessions`; removal must not wait
    // for `sms` while holding `sessions`, `action_scope` or `admission`.
    let actions = Arc::new(SmsActions::default());
    let (_dir, core, device) = fixture(actions).await?;
    let scope = core.action_scope.lock().unwrap()[&device].clone();
    let guard = core.pairing_gate.clone().lock_owned().await;
    let mut delta = crate::store::members::SetupDelta::default();
    delta.removed = vec![device.clone()];
    let publish = core.setup_publish(guard, None, None);
    let held = core.sms.lock().unwrap();
    let removal = std::thread::spawn(move || publish(delta));
    std::thread::sleep(Duration::from_millis(200));
    let free = core.sessions.try_lock().is_ok()
        && core.action_scope.try_lock().is_ok()
        && core.admission.try_lock().is_ok();
    drop(held);
    removal.join().expect("setup removal");
    assert!(free, "setup removal waited for SMS while holding other locks");
    assert!(*scope.cancelled.borrow());
    assert!(!core.action_scope.lock().unwrap().contains_key(&device));
    core.shutdown_actions().await
}
#[tokio::test]
async fn sms_receive_masks_copies_secret_deduplicates_and_never_persists_content()->Result<()> {
    let actions=Arc::new(SmsActions::default());
    let (dir,core,device)=fixture(actions.clone()).await?;
    let mut config=core.config();config.notification_preview=false;core.config.send_replace(config);
    let (tx,mut rx)=mpsc::channel(10);
    let message=sms_message("Tu clave dinámica es 482913. No la compartas.");
    core.receive_test(&core.store,&device,Message::Sms(message.clone()),&mut None,&tx).await?;
    assert!(matches!(rx.recv().await,Some(Message::Ack(Ack{deduplicated:false,..}))));
    assert_eq!(*actions.clipboard.lock().unwrap(),vec![("482913".into(),true)]);
    let n=actions.notices.lock().unwrap()[0].clone();
    assert_eq!(n.summary,"Code copied from BancoEstado");assert!(n.body.contains("••••••"));assert!(!n.body.contains("482913"));
    assert_eq!(n.actions,vec![("sms-code","Copy Code"),("sms-text","Copy Text")]);
    assert!(!n.transient);assert_eq!((n.urgency,n.expires),(1,-1));
    core.receive_test(&core.store,&device,Message::Sms(message),&mut None,&tx).await?;
    assert!(matches!(rx.recv().await,Some(Message::Ack(Ack{deduplicated:true,..}))));
    assert_eq!(actions.notices.lock().unwrap().len(),1);
    let bytes=std::fs::read(dir.path().join("data/state.sqlite3"))?;
    assert!(!bytes.windows(6).any(|w|w==b"482913"));
    // Explicit clipboard sharing fails closed on the retained secret payload.
    core.clipboard_test_idle().await;
    assert!(core.sms.lock().unwrap().messages.len()==1);
    let _session=admit_ui_test_phone(&core,&device,1)?;
    assert!(core.share_clipboard(crate::outbox::Targets::Devices(vec![device.clone()])).await.is_err());
    core.shutdown_actions().await
}
#[tokio::test]
async fn sms_locked_disabled_stale_and_ambiguous_do_not_copy()->Result<()> {
    let actions=Arc::new(SmsActions::default());actions.locked.store(true,Ordering::SeqCst);
    let (_dir,core,device)=fixture(actions.clone()).await?;
    let (tx,mut rx)=mpsc::channel(10);
    core.receive_test(&core.store,&device,Message::Sms(sms_message("OTP 482913")),&mut None,&tx).await?;rx.recv().await;
    assert!(actions.clipboard.lock().unwrap().is_empty());
    assert_eq!(actions.notices.lock().unwrap()[0].summary,"BancoEstado");
    assert!(actions.notices.lock().unwrap()[0].body.contains("••••••"));
    actions.locked.store(false,Ordering::SeqCst);
    let mut config=core.config();config.copy_sms_codes=false;core.config.send_replace(config);
    core.receive_test(&core.store,&device,Message::Sms(sms_message("OTP 7731-22")),&mut None,&tx).await?;rx.recv().await;
    core.receive_test(&core.store,&device,Message::Sms(sms_message("Tu código es 4821 o 9921")),&mut None,&tx).await?;rx.recv().await;
    assert!(actions.notices.lock().unwrap()[2].body.contains("•••• o ••••"));
    assert_eq!(actions.notices.lock().unwrap()[2].actions,vec![("sms-text","Copy Text")]);
    let mut stale=sms_message("OTP 333444");stale.received_at=crate::now_ms()-120_001;
    core.receive_test(&core.store,&device,Message::Sms(stale),&mut None,&tx).await?;rx.recv().await;
    assert_eq!(actions.notices.lock().unwrap().len(),3);assert!(actions.clipboard.lock().unwrap().is_empty());
    core.shutdown_actions().await
}
#[tokio::test]
async fn sms_newer_clipboard_wins_and_manual_copy_retries_with_secret_handling()->Result<()> {
    let actions=Arc::new(SmsActions::default());let (_dir,core,device)=fixture(actions.clone()).await?;
    let mut message=sms_message("OTP 482913");message.received_at-=1000;
    let (_,token)=core.observe_watched_clipboard(false);
    core.clipboard_test_read(token,Some(crate::ui::clipboard::Content::Text("newer human copy".into()))).await;
    let (tx,mut rx)=mpsc::channel(10);
    core.receive_test(&core.store,&device,Message::Sms(message.clone()),&mut None,&tx).await?;rx.recv().await;
    assert!(actions.clipboard.lock().unwrap().is_empty());
    assert_eq!(actions.notices.lock().unwrap()[0].summary,"BancoEstado");
    let target=crate::sms::Target{device,id:message.transfer_id};
    core.copy_sms(target.clone(),true).await;
    core.copy_sms(target,false).await;
    assert_eq!(*actions.clipboard.lock().unwrap(),vec![("482913".into(),true),("OTP 482913".into(),true)]);
    core.shutdown_actions().await
}
#[tokio::test]
async fn sms_copy_failure_is_masked_and_pair_off_rejects_without_notice()->Result<()> {
    let actions=Arc::new(SmsActions::default());actions.fail.store(true,Ordering::SeqCst);
    let (_dir,core,device)=fixture(actions.clone()).await?;let (tx,mut rx)=mpsc::channel(10);
    core.receive_test(&core.store,&device,Message::Sms(sms_message("OTP 482913")),&mut None,&tx).await?;rx.recv().await;
    assert_eq!(actions.notices.lock().unwrap()[0].summary,"Couldn't copy code from BancoEstado");
    core.store.pair_settings.lock().unwrap().insert(device.clone(),vec![PeerSetting {
        key:format!("{device}/{}/sms",core.identity.device_id),enabled:false,hlc:1,writer_device:device.clone(),
    }]);
    core.receive_test(&core.store,&device,Message::Sms(sms_message("OTP 123456")),&mut None,&tx).await?;
    assert!(matches!(rx.recv().await,Some(Message::Nack(Nack{code:NackCode::UnsupportedKind,..}))));
    assert_eq!(actions.notices.lock().unwrap().len(),1);
    core.shutdown_actions().await
}

#[tokio::test]
async fn sms_mesh_copy_uses_sms_policy_even_when_clipboard_receive_is_off()->Result<()> {
    let actions=Arc::new(SmsActions::default());let (_dir,core,device)=fixture(actions.clone()).await?;
    let hello=Hello{
        setup: None,
 sms_activated: None,version:1,device_id:device.clone(),name:"SMS phone".into(),capabilities:vec!["mesh".into(),pneu_proto::CAP_SMS.into()],role:Some(DeviceRole::Phone),addresses:None,paused:None};
    core.store.remember_peer_hello(hello,Arc::new(AtomicU64::new(1)),1,false).await?;
    core.store.settings_fields(core.identity.device_id.clone(),device.clone(),true).await?;
    core.store.settings_edit(core.identity.device_id.clone(),device.clone(),true,format!("{device}/{}/clipboard",core.identity.device_id),false).await?;
    let mut store=core.store.clone();store.mesh=true;
    let (tx,mut rx)=mpsc::channel(10);
    core.receive_test(&store,&device,Message::Sms(sms_message("OTP 482913")),&mut None,&tx).await?;rx.recv().await;
    assert_eq!(*actions.clipboard.lock().unwrap(),vec![("482913".into(),true)]);
    core.shutdown_actions().await
}

#[tokio::test]
async fn sms_notification_actions_are_revoked_when_the_phone_is_unpaired()->Result<()> {
    let actions=Arc::new(SmsActions::default());let (_dir,core,device)=fixture(actions.clone()).await?;
    let _session=admit_ui_test_phone(&core,&device,1)?;
    let mut config=core.config();config.copy_sms_codes=false;core.config.send_replace(config);
    let message=sms_message("OTP 482913");let target=crate::sms::Target{device:device.clone(),id:message.transfer_id.clone()};
    let (tx,mut rx)=mpsc::channel(10);
    core.receive_test(&core.store,&device,Message::Sms(message),&mut None,&tx).await?;rx.recv().await;
    core.unpair_device(device).await?;assert!(core.sms.lock().unwrap().messages.is_empty());
    core.copy_sms(target,true).await;assert!(actions.clipboard.lock().unwrap().is_empty());
    core.shutdown_actions().await
}

#[tokio::test]
async fn sms_secret_helper_lives_for_sixty_seconds_and_expires_without_persistence()->Result<()> {
    let actions=Arc::new(SmsActions::default());let (_dir,core,device)=fixture(actions.clone()).await?;
    let (tx,mut rx)=mpsc::channel(10);
    core.receive_test(&core.store,&device,Message::Sms(sms_message("OTP 482913")),&mut None,&tx).await?;rx.recv().await;
    assert_eq!(actions.drains.load(Ordering::SeqCst),0);
    tokio::time::pause();tokio::time::advance(Duration::from_secs(59)).await;
    for _ in 0..20 {tokio::task::yield_now().await;}
    assert_eq!(actions.drains.load(Ordering::SeqCst),0,"must not clear before 60 seconds");
    tokio::time::advance(Duration::from_secs(2)).await;
    for _ in 0..100 {tokio::task::yield_now().await;}
    assert_eq!(actions.drains.load(Ordering::SeqCst),1,"the secret helper is stopped and reaped at the deadline");
    tokio::time::resume();core.shutdown_actions().await
}

#[tokio::test]
async fn sms_settings_stay_hidden_until_the_phone_has_opted_in_once()->Result<()> {
    let (_dir,core,device)=fixture(Arc::new(SmsActions::default())).await?;
    let mut hello=Hello{
        setup: None,
sms_activated:None,version:1,device_id:device.clone(),name:"SMS phone".into(),capabilities:vec!["mesh".into(),pneu_proto::CAP_SMS.into()],role:Some(DeviceRole::Phone),addresses:None,paused:None};
    let current=Arc::new(AtomicU64::new(1));
    core.store.remember_peer_hello(hello.clone(),current.clone(),1,false).await?;
    core.store.settings_fields(core.identity.device_id.clone(),device.clone(),true).await?;
    assert!(!core.ui_snapshot().sms_available,"capability alone must not show the section");
    hello.sms_activated=Some(true);core.store.remember_peer_hello(hello.clone(),current.clone(),1,false).await?;
    assert!(core.ui_snapshot().sms_available);
    hello.sms_activated=Some(false);core.store.remember_peer_hello(hello,current,1,false).await?;
    assert!(core.ui_snapshot().sms_available,"keep the setting available after first activation");
    core.shutdown_actions().await
}

#[tokio::test]
async fn sms_burst_sender_retention_is_bounded() -> Result<()> {
    let actions = Arc::new(SmsActions::default());
    let (_dir, core, device) = fixture(actions.clone()).await?;
    let (tx, mut rx) = mpsc::channel(1);
    for i in 0..300 {
        let mut message = sms_message("Ordinary message");
        message.sender = format!("sender {i}");
        core.receive_test(&core.store, &device, Message::Sms(message), &mut None, &tx).await?;
        assert!(matches!(rx.recv().await, Some(Message::Ack(_))));
    }
    {
        let state = core.sms.lock().unwrap();
        let burst = &state.bursts[&device];
        assert_eq!(burst.count, 300);
        assert_eq!(burst.senders.len(), 3);
        assert_eq!(state.messages.len(), 256);
    }
    assert!(actions.notices.lock().unwrap().last().unwrap().body.ends_with("and others"));
    core.shutdown_actions().await
}

#[tokio::test]
async fn sms_stale_receive_cannot_repopulate_targets_after_unpair() -> Result<()> {
    let actions = Arc::new(SmsActions::default());
    let (_dir, core, device) = fixture(actions.clone()).await?;
    let _session = admit_ui_test_phone(&core, &device, 1)?;
    let scope = core.action_scope.lock().unwrap()[&device].clone();
    let origin = ActionOrigin::captured(&core.store, &device);
    assert!(scope.allows(&origin)); // A receive passed its initial admission check.
    let message = sms_message("Old text");
    let target = crate::sms::Target { device: device.clone(), id: message.transfer_id.clone() };
    core.unpair_device(device.clone()).await?;
    // Its delayed insertion races after the purge, before a new pairing scope.
    assert!(core.remember_sms(&core.store, &scope, &origin, target.clone(), message).is_none());
    core.action_scope.lock().unwrap().insert(device, ActionScope::new());
    core.copy_sms(target, false).await;
    assert!(core.sms.lock().unwrap().messages.is_empty());
    assert!(actions.clipboard.lock().unwrap().is_empty());
    core.shutdown_actions().await
}

#[tokio::test]
async fn sms_ordinary_copy_rechecks_sms_permission_after_preparation() -> Result<()> {
    let actions = Arc::new(SmsActions::default());
    let (_dir, core, device) = fixture(actions.clone()).await?;
    let message = sms_message("An ordinary message");
    let target = crate::sms::Target { device: device.clone(), id: message.transfer_id.clone() };
    let (tx, mut rx) = mpsc::channel(10);
    core.receive_test(&core.store, &device, Message::Sms(message), &mut None, &tx).await?;
    rx.recv().await;
    actions.block_prepare.store(true, Ordering::SeqCst);
    let copying = tokio::spawn({let core=core.clone(); async move {core.copy_sms(target, false).await}});
    tokio::time::timeout(Duration::from_secs(2), actions.prepare_entered.notified()).await?;
    core.store.pair_settings.lock().unwrap().insert(device.clone(), vec![PeerSetting {
        key:format!("{device}/{}/sms",core.identity.device_id), enabled:false, hlc:1, writer_device:device,
    }]);
    core.store.settings_changed.send_modify(|r| *r=r.wrapping_add(1));
    actions.prepare_release.notify_one();
    tokio::time::timeout(Duration::from_secs(2), copying).await??;
    assert!(actions.clipboard.lock().unwrap().is_empty());
    core.shutdown_actions().await
}

#[tokio::test]
async fn sms_installed_secret_survives_reconnect_until_expiry_or_explicit_revocation() -> Result<()> {
    for ending in ["expiry", "policy", "unpair"] {
        let actions = Arc::new(SmsActions::default());
        let (_dir, core, device) = fixture(actions.clone()).await?;
        let _session = admit_ui_test_phone(&core, &device, 1)?;
        let scope = core.action_scope.lock().unwrap()[&device].clone();
        let mut store = core.store.clone();
        store.action_connection_id = Some(1);
        let (tx, mut rx) = mpsc::channel(10);
        core.receive_test(&store, &device, Message::Sms(sms_message("OTP 482913")), &mut None, &tx).await?;
        rx.recv().await;
        core.clipboard_test_idle().await;
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(20)).await;
        scope.connection_generation.store(2, Ordering::SeqCst);
        scope.generation_changed.send_replace(2);
        for _ in 0..100 { tokio::task::yield_now().await; }
        assert_eq!(actions.drains.load(Ordering::SeqCst), 0, "reconnection must not clear an installed secret");
        if ending == "expiry" {
            tokio::time::advance(Duration::from_secs(39)).await;
            for _ in 0..100 { tokio::task::yield_now().await; }
            assert_eq!(actions.drains.load(Ordering::SeqCst), 0, "must preserve the original 60-second deadline");
            tokio::time::advance(Duration::from_secs(2)).await;
        }
        tokio::time::resume();
        if ending == "policy" {
            core.store.pair_settings.lock().unwrap().insert(device.clone(), vec![PeerSetting {
                key:format!("{device}/{}/sms",core.identity.device_id), enabled:false, hlc:1, writer_device:device,
            }]);
            core.store.settings_changed.send_modify(|r| *r=r.wrapping_add(1));
        } else if ending == "unpair" {
            core.unpair_device(device).await?;
        }
        for _ in 0..100 { tokio::task::yield_now().await; }
        assert_eq!(actions.drains.load(Ordering::SeqCst), 1, "secret must clear on {ending}");
        core.shutdown_actions().await?;
    }
    Ok(())
}

// No DesktopActions: clipboard installation and expiry stay in this fixture;
// peer delivery queues are inspected without opening a connection.
async fn assert_sms_copy_text_stays_secret(text: &str) -> Result<()> {
    let actions = Arc::new(SmsActions::default());
    let (_dir, core, device) = fixture(actions.clone()).await?;
    let computer = Id::new(crate::random_hex(16))?;
    core.store
        .pair(computer.clone(), Hash::new(crate::random_hex(32))?)
        .await?;
    let _phone_session = admit_ui_test_phone(&core, &device, 1)?;
    let _computer_session = admit_ui_test_phone(&core, &computer, 2)?;
    core.sessions
        .lock()
        .unwrap()
        .sessions
        .get_mut(&computer)
        .unwrap()
        .role = "computer".into();
    let mut config = core.config();
    config.clipboard_mode = crate::config::ClipboardMode::Automatic;
    config.clipboard_sync_to_phone = true;
    core.config.send_replace(config);
    assert_eq!(core.automatic_target().unwrap().recipients.len(), 2);
    assert!(crate::sms::detect(text).is_none());
    let before = core.store.clipboard_snapshot().await?;
    let (tx, mut rx) = mpsc::channel(1);
    core.receive_test(
        &core.store,
        &device,
        Message::Sms(sms_message(text)),
        &mut None,
        &tx,
    )
    .await?;
    assert!(matches!(rx.recv().await, Some(Message::Ack(_))));
    assert!(actions.clipboard.lock().unwrap().is_empty());
    let notice = actions.notices.lock().unwrap()[0].clone();
    assert_eq!(notice.actions, vec![("sms-text", "Copy Text")]);
    core.copy_sms(notice.sms_target.unwrap(), false).await;
    core.clipboard_test_idle().await;
    assert_eq!(
        *actions.clipboard.lock().unwrap(),
        vec![(text.into(), true)]
    );
    assert!(core.automatic.lock().unwrap().selections.is_empty());
    assert!(core.automatic.lock().unwrap().latest.is_empty());
    core.set_setting("clipboard_mode".into(), "manual".into())
        .await?;
    for peer in [&device, &computer] {
        assert!(
            core.share_clipboard(crate::outbox::Targets::Devices(vec![peer.clone()]))
                .await
                .is_err()
        );
    }
    let after = core.store.clipboard_snapshot().await?;
    assert_eq!((after.0, after.1), (before.0, before.1));
    assert!(
        before.2.is_empty() && after.2.is_empty(),
        "SMS must not enter clipboard history"
    );
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(59)).await;
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
    assert_eq!(actions.drains.load(Ordering::SeqCst), 0);
    tokio::time::advance(Duration::from_secs(2)).await;
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        actions.drains.load(Ordering::SeqCst),
        1,
        "Copy Text must expire like Copy Code"
    );
    tokio::time::resume();
    assert!(core.automatic.lock().unwrap().latest.is_empty());
    core.shutdown_actions().await
}

#[tokio::test]
async fn sms_alphanumeric_copy_text_is_secret_unshared_and_expires() -> Result<()> {
    assert_sms_copy_text_stays_secret("Your code is ab12cd").await
}

#[tokio::test]
async fn sms_two_number_copy_text_is_secret_unshared_and_expires() -> Result<()> {
    assert_sms_copy_text_stays_secret("Tu código es 4821 o 9921").await
}

#[tokio::test]
async fn sms_copy_text_expiry_preserves_a_newer_human_copy() -> Result<()> {
    let actions = Arc::new(SmsActions::default());
    let (_dir, core, device) = fixture(actions.clone()).await?;
    core.set_setting("clipboard_mode".into(), "manual".into())
        .await?;
    let (tx, mut rx) = mpsc::channel(1);
    core.receive_test(
        &core.store,
        &device,
        Message::Sms(sms_message("Your code is ab12cd")),
        &mut None,
        &tx,
    )
    .await?;
    rx.recv().await;
    let target = actions.notices.lock().unwrap()[0]
        .sms_target
        .clone()
        .unwrap();
    core.copy_sms(target, false).await;
    core.clipboard_test_idle().await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(30)).await;
    let (_, token) = core.observe_watched_clipboard(false);
    core.clipboard_test_read(
        token,
        Some(crate::ui::clipboard::Content::Text(
            "newer human copy".into(),
        )),
    )
    .await;
    core.clipboard_test_idle().await;
    tokio::time::advance(Duration::from_secs(31)).await;
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
    tokio::time::resume();
    // The old secret's timer must preserve the new human clipboard authority.
    let _session = admit_ui_test_phone(&core, &device, 1)?;
    core.share_clipboard(crate::outbox::Targets::Devices(vec![device.clone()]))
        .await?;
    let work = core
        .take_automatic(&device, 1)
        .expect("newer copy remains shareable");
    assert!(matches!(work.selection, OutgoingSelection::Text(c) if c.text == "newer human copy"));
    core.shutdown_actions().await
}

async fn agent_codes_on(core: &Core) -> Result<()> {
    core.set_setting("agent_sms_codes".into(), true.into()).await
}
async fn agent_code_now(core: &Core, since: u64) -> Result<crate::sms::AgentCodeReply> {
    core.agent_sms_code(since, Duration::ZERO, None).await
}
fn data_files_contain(dir: &std::path::Path, needle: &[u8]) -> Result<bool> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_file() && std::fs::read(&path)?.windows(needle.len()).any(|w| w == needle) {
            return Ok(true);
        }
    }
    Ok(false)
}

#[tokio::test]
async fn agent_code_is_recorded_while_locked_with_copy_off_and_never_persisted() -> Result<()> {
    let actions = Arc::new(SmsActions::default());
    actions.locked.store(true, Ordering::SeqCst);
    let (dir, core, device) = fixture(actions.clone()).await?;
    let mut config = core.config();
    config.copy_sms_codes = false;
    config.notification_preview = false;
    core.config.send_replace(config);
    agent_codes_on(&core).await?;
    let since = crate::now_ms();
    let (tx, mut rx) = mpsc::channel(10);
    core.receive_test(&core.store, &device, Message::Sms(sms_message("Tu clave dinámica es 482913.")), &mut None, &tx).await?;
    rx.recv().await;
    let after = crate::now_ms();
    let crate::sms::AgentCodeReply::Code(code, count) = agent_code_now(&core, since).await? else {
        bail!("expected a code");
    };
    assert_eq!((code.code.as_str(), code.sender.as_str(), count), ("482913", "BancoEstado", 1));
    assert!((since..=after).contains(&code.arrived_at), "arrival uses the desktop clock");
    assert!(!format!("{code:?}").contains("482913"));
    // Several callers may read it; reading does not consume it.
    assert!(matches!(agent_code_now(&core, since).await?, crate::sms::AgentCodeReply::Code(..)));
    assert!(actions.clipboard.lock().unwrap().is_empty());
    // Ambiguous or code-less SMS record nothing new.
    let later = crate::now_ms() + 1;
    for text in ["Tu código es 4821 o 9921", "Hola, llego tarde"] {
        core.receive_test(&core.store, &device, Message::Sms(sms_message(text)), &mut None, &tx).await?;
        rx.recv().await;
    }
    assert!(matches!(agent_code_now(&core, later).await?, crate::sms::AgentCodeReply::Timeout(_)));
    core.shutdown_actions().await?;
    assert!(!data_files_contain(&dir.path().join("data"), b"482913")?);
    assert!(!data_files_contain(&dir.path().join("config"), b"482913")?);
    Ok(())
}

#[tokio::test]
async fn agent_codes_received_while_off_are_never_exposed() -> Result<()> {
    let actions = Arc::new(SmsActions::default());
    let (_dir, core, device) = fixture(actions).await?;
    assert!(!core.config().agent_sms_codes, "off by default");
    let (tx, mut rx) = mpsc::channel(10);
    core.receive_test(&core.store, &device, Message::Sms(sms_message("OTP 482913")), &mut None, &tx).await?;
    rx.recv().await;
    assert!(matches!(agent_code_now(&core, 0).await?, crate::sms::AgentCodeReply::Off));
    assert!(core.sms.lock().unwrap().agent_codes.is_empty());
    agent_codes_on(&core).await?;
    assert!(core.config().agent_sms_codes);
    assert!(matches!(agent_code_now(&core, 0).await?, crate::sms::AgentCodeReply::Timeout(_)));
    // Turning the setting off drops recorded codes, so on again exposes nothing.
    core.receive_test(&core.store, &device, Message::Sms(sms_message("OTP 551204")), &mut None, &tx).await?;
    rx.recv().await;
    assert!(matches!(agent_code_now(&core, 0).await?, crate::sms::AgentCodeReply::Code(..)));
    core.set_setting("agent_sms_codes".into(), false.into()).await?;
    assert!(core.sms.lock().unwrap().agent_codes.is_empty());
    agent_codes_on(&core).await?;
    assert!(matches!(agent_code_now(&core, 0).await?, crate::sms::AgentCodeReply::Timeout(_)));
    core.shutdown_actions().await
}

#[tokio::test]
async fn agent_codes_respect_receive_policy_and_are_purged_on_unpair_and_setup_removal() -> Result<()> {
    for ending in ["policy", "unpair", "setup"] {
        let actions = Arc::new(SmsActions::default());
        let (_dir, core, device) = fixture(actions).await?;
        let _session = admit_ui_test_phone(&core, &device, 1)?;
        agent_codes_on(&core).await?;
        let (tx, mut rx) = mpsc::channel(10);
        if ending == "policy" {
            core.store.pair_settings.lock().unwrap().insert(device.clone(), vec![PeerSetting {
                key: format!("{device}/{}/sms", core.identity.device_id), enabled: false, hlc: 1, writer_device: device.clone(),
            }]);
        }
        core.receive_test(&core.store, &device, Message::Sms(sms_message("OTP 482913")), &mut None, &tx).await?;
        rx.recv().await;
        if ending == "policy" {
            assert!(core.sms.lock().unwrap().agent_codes.is_empty());
            core.shutdown_actions().await?;
            continue;
        }
        assert_eq!(core.sms.lock().unwrap().agent_codes.len(), 1);
        if ending == "unpair" {
            core.unpair_device(device.clone()).await?;
        } else {
            let guard = core.pairing_gate.clone().lock_owned().await;
            let mut delta = crate::store::members::SetupDelta::default();
            delta.removed = vec![device.clone()];
            core.setup_publish(guard, None, None)(delta);
        }
        assert!(core.sms.lock().unwrap().agent_codes.is_empty(), "purged on {ending}");
        assert!(matches!(agent_code_now(&core, 0).await?, crate::sms::AgentCodeReply::Timeout(_)));
        core.shutdown_actions().await?;
    }
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn sms_code_ipc_waits_times_out_reports_off_and_leaves_other_clients_working() -> Result<()> {
    use crate::ipc::{self, Command, sms_code_cli, sms_code_exit as exit};
    async fn cli(socket: &std::path::Path, args: &[&str]) -> (i32, String, String) {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = sms_code_cli(socket, &args, &mut out, &mut err).await;
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }
    let actions = Arc::new(SmsActions::default());
    let (_dir, core, device) = fixture(actions).await?;
    let socket = core.paths.socket.clone();
    // Daemon not reachable, and usage errors before any connection.
    let (code, out, err) = cli(&socket, &["--since", "0", "--wait", "0"]).await;
    assert_eq!((code, out.as_str()), (exit::UNREACHABLE, ""));
    assert!(err.contains("not running"));
    for bad in [&["--wait", "1"][..], &["--since"], &["--since", "-1"], &["--since", "0", "--bogus"], &["--since", "0", "--since", "1"], &["--since", "0", "--wait", "x"]] {
        assert_eq!(cli(&socket, bad).await.0, exit::USAGE, "{bad:?}");
    }
    let (listener, _owner) = ipc::bind(&socket)?;
    let (stop, rx) = watch::channel(false);
    let server = tokio::spawn(ipc::serve(core.clone(), listener, rx));
    // Setting off (the default).
    let (code, out, err) = cli(&socket, &["--since", "0", "--wait", "5"]).await;
    assert_eq!((code, out.as_str()), (exit::OFF, ""));
    assert!(err.contains("agent_sms_codes"));
    ipc::request(&socket, ipc::set_command(&["agent_sms_codes".into(), "on".into()])?).await?;
    assert!(core.config().agent_sms_codes);
    assert!(std::fs::read_to_string(&core.paths.config)?.contains("agent_sms_codes = true"));
    // Timeout.
    let started = std::time::Instant::now();
    let (code, out, _) = cli(&socket, &["--since", "0", "--wait", "1"]).await;
    assert_eq!((code, out.as_str()), (exit::TIMEOUT, ""));
    assert!(started.elapsed() >= Duration::from_millis(900));
    // A waiting request returns when a matching SMS arrives; others still work.
    let since = crate::now_ms().to_string();
    let waiting = tokio::spawn({
        let socket = socket.clone();
        let since = since.clone();
        async move { cli(&socket, &["--since", &since, "--wait", "30", "--sender", "banco", "--json"]).await }
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        while core.agent_waiters.waiting() == 0 { tokio::time::sleep(Duration::from_millis(10)).await; }
    }).await?;
    let status = ipc::request(&socket, Command::Status).await?;
    assert_eq!(status["config"]["agent_sms_codes"], true);
    let (tx, mut rx) = mpsc::channel(10);
    let mut other = sms_message("Your Google code is 111222");
    other.sender = "Google".into();
    core.receive_test(&core.store, &device, Message::Sms(other), &mut None, &tx).await?;
    rx.recv().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!waiting.is_finished(), "--sender must ignore other senders");
    core.receive_test(&core.store, &device, Message::Sms(sms_message("OTP 482913")), &mut None, &tx).await?;
    rx.recv().await;
    let (code, out, err) = tokio::time::timeout(Duration::from_secs(5), waiting).await??;
    assert_eq!((code, err.as_str()), (0, ""));
    let reply: serde_json::Value = serde_json::from_str(&out)?;
    assert_eq!(reply["code"], "482913");
    assert_eq!(reply["sender"], "BancoEstado");
    assert_eq!(reply["count"], 1);
    assert!(reply["received_at"].as_u64().unwrap() >= since.parse::<u64>()?);
    // Plain output is only the code; count spans distinct values without --sender.
    let (code, out, _) = cli(&socket, &["--since", &since, "--wait", "0"]).await;
    assert_eq!((code, out.as_str()), (0, "482913\n"));
    let (code, _, err) = cli(&socket, &["--since", &since, "--wait", "0", "--sender", "SII"]).await;
    assert_eq!(code, exit::TIMEOUT);
    assert!(err.trim_end().ends_with("did reach this computer: 2"), "{err}");
    let (_, out, _) = cli(&socket, &["--since", &since, "--wait", "0", "--json"]).await;
    assert_eq!(serde_json::from_str::<serde_json::Value>(&out)?["count"], 2);
    // A client that goes away mid-wait releases its waiter slot.
    let abandoned = tokio::spawn({
        let socket = socket.clone();
        async move { cli(&socket, &["--since", "99999999999999", "--wait", "300"]).await }
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        while core.agent_waiters.waiting() == 0 { tokio::time::sleep(Duration::from_millis(10)).await; }
    }).await?;
    abandoned.abort();
    tokio::time::timeout(Duration::from_secs(5), async {
        while core.agent_waiters.waiting() != 0 { tokio::time::sleep(Duration::from_millis(10)).await; }
    }).await?;
    // Turning the setting off during a wait ends it with the off result.
    let waiting = tokio::spawn({
        let socket = socket.clone();
        async move { cli(&socket, &["--since", "99999999999999", "--wait", "30"]).await }
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        while core.agent_waiters.waiting() == 0 { tokio::time::sleep(Duration::from_millis(10)).await; }
    }).await?;
    ipc::request(&socket, ipc::set_command(&["agent_sms_codes".into(), "false".into()])?).await?;
    let (code, out, _) = tokio::time::timeout(Duration::from_secs(5), waiting).await??;
    assert_eq!((code, out.as_str()), (exit::OFF, ""));
    assert!(std::fs::read_to_string(&core.paths.config)?.contains("agent_sms_codes = false"));
    let _ = stop.send(true);
    tokio::time::timeout(Duration::from_secs(5), server).await???;
    core.shutdown_actions().await
}

#[cfg(unix)]
#[tokio::test]
async fn sms_code_wait_ends_on_daemon_shutdown() -> Result<()> {
    let (_dir, core, _device) = fixture(Arc::new(SmsActions::default())).await?;
    agent_codes_on(&core).await?;
    let waiting = tokio::spawn({
        let core = core.clone();
        async move { core.agent_sms_code(0, Duration::from_secs(300), None).await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    core.request_shutdown();
    assert!(tokio::time::timeout(Duration::from_secs(5), waiting).await??.is_err());
    core.shutdown_actions().await
}
