//! Per-user Windows daemon integrations, with optional interactive presentation.
use super::{Command, window::SendRequest, window_process::Child};
use crate::{Core, Event, actions::DesktopActions};
use anyhow::Result;
use std::{sync::Arc, time::Duration};
use tokio::sync::{mpsc, watch};

pub(crate) fn require_ui(_core: &Core) -> Result<()> {
    require_ui_session()
}
pub(crate) fn require_ui_session() -> Result<()> {
    super::clipboard::interactive()
        .map_err(|_| anyhow::anyhow!("desktop UI requires an interactive Windows session"))
}
pub async fn run(
    core: Arc<Core>,
    actions: Arc<DesktopActions>,
    mut stop: watch::Receiver<bool>,
) -> Result<()> {
    let interactive = require_ui(&core).is_ok();
    let (commands, mut rx) = mpsc::channel(32);
    let tray = if interactive {
        match super::tray::start(core.ui_snapshot(), core.config(), commands).await {
            Ok(tray) => Some(tray),
            Err(error) => {
                eprintln!("pneud: tray unavailable: {error:#}");
                None
            }
        }
    } else {
        eprintln!("pneud: tray and window unavailable: no interactive Windows session");
        None
    };
    let mut activations = actions.take_activations();
    let mut events = core.subscribe();
    let mut watcher = if interactive {
        super::clipboard::Watch::start(core.clone()).ok()
    } else {
        None
    };
    let mut window: Option<Child> = None;
    let mut last_request = 0;
    let mut last_blocked = None;
    let mut jobs = tokio::task::JoinSet::new();
    if interactive {
        let (core, actions) = (core.clone(), actions.clone());
        jobs.spawn(async move { post_joined(&core, &actions).await });
    }
    let mut requests = Some(super::window_setup::Requests::default());
    let mut request_job: Option<
        futures_util::future::BoxFuture<'static, super::window_setup::Requests>,
    > = None;
    let mut timer = tokio::time::interval(Duration::from_secs(1));
    while !*stop.borrow() {
        let mut update_tray = true;
        let mut sync_requests = true;
        tokio::select! {
            state = async { request_job.as_mut().expect("link request job").await }, if request_job.is_some() => {
                request_job = None;
                requests = Some(state);
                sync_requests = false;
            },

            _ = stop.changed() => break,
            _ = timer.tick() => {
                if watcher.as_ref().is_some_and(|w| w.is_finished()) {
                    if let Some(watcher) = watcher.take() { watcher.shutdown().await; }
                    eprintln!("pneud: clipboard watcher stopped; reconnecting");
                }
                if interactive && watcher.is_none() { watcher = super::clipboard::Watch::start(core.clone()).ok(); }
            }
            Some(activation) = async { match &mut activations { Some(rx) => rx.recv().await, None => std::future::pending().await } } => {
                let core = core.clone(); let actions = actions.clone();
                jobs.spawn(async move {
                    if let Err(error) = actions.notification_action(&core, activation).await {
                        eprintln!("pneud: notification action: {error:#}");
                        core.request_window(false);
                    }
                });
            },
            Some(_) = jobs.join_next(), if !jobs.is_empty() => {},
            Some(command) = rx.recv() => match command {
                Command::SetupDecision { requests, allow } => super::window_setup::decide(&core, &requests, allow).await,
                Command::Window { .. } => core.request_window(false),
                Command::ShowClipboardHistory => core.request_history_window(),
                Command::CopyClipboardHistory(id) => {let core=core.clone();jobs.spawn(async move {if let Err(error)=core.copy_clipboard_history(id).await {eprintln!("pneud: clipboard copy failed: {error}");}});},
                Command::ChooseFolder => core.request_window(true),
                Command::AddDevice { .. } => core.request_add_device_with_activation(None),
                Command::RemoveDevice { device, .. } => core.request_remove_window(device, None),
                Command::Quit => core.request_shutdown(),
                Command::OpenFolder => {
                    let folder = core.config().save_path;
                    jobs.spawn(async move {
                        if let Err(error) = crate::actions::open_folder(&folder).await {
                            eprintln!("pneud: couldn't open received files: {error:#}");
                        }
                    });
                }
                Command::SendFiles { recipients, targeted } => {
                    if let Err(error) = core.present_send(SendRequest { id: crate::random_hex(16), paths: None, targets: recipients, clipboard: false, targeted, error: None }) { eprintln!("pneud: send unavailable: {error:#}"); }
                }
                Command::Ring {device,connection,action} => { if let Err(error)=core.ring_phone(device,connection,action) { eprintln!("pneud: ring unavailable: {error}"); } }
                Command::SendClipboard(recipients) => {
                    if let Err(error) = core.present_send(SendRequest { id: crate::random_hex(16), paths: None, targets: recipients, clipboard: true, targeted: false, error: None }) { eprintln!("pneud: send unavailable: {error:#}"); }
                }
                command => {
                    let core = core.clone();
                    jobs.spawn(async move {
                        let result = match command {
                            Command::CopySms {target,code} => {core.copy_sms(target,code).await;Ok(())},
                            Command::Toggle(toggle) => core.toggle_setting(toggle).await,
                            Command::ClipboardMode(mode) => core.set_setting("clipboard_mode".into(), serde_json::json!(mode)).await,
                            Command::RetryTransfer { operation, artifact, device } => core.retry_transfer_artifact(operation, Some(artifact), device).await,
                            _ => unreachable!(),
                        };
                        if let Err(error) = result { eprintln!("pneud: tray action: {error:#}"); let _ = core.present_send_error(error.to_string()); }
                    });
                }
            },
            event = events.recv() => match event {
                Ok(Event::WindowClosed { request }) => {
                    if let Err(error) = super::windows_close::show(&core, &actions, request).await {
                        eprintln!("pneud: first-close notice: {error:#}");
                    }
                },
                Ok(Event::TransferProgress { .. }) => update_tray = false,
                Ok(event) => {
                    use super::notifications::Notice;
                    let notice = match &event {
                        Event::Blocked { address, .. } if last_blocked.is_none_or(|time: std::time::Instant| time.elapsed() >= Duration::from_secs(3600)) => { last_blocked = Some(std::time::Instant::now()); Some(Notice::blocked(address)) },
                        Event::ComputerPaired { name, .. } if !core.window_focused() => Some(Notice::paired(name)),
                        Event::RemoteUnpaired { name } => Some(Notice::unpaired(name)),
                        Event::Paired { .. } => {
                            let (core, actions) = (core.clone(), actions.clone());
                            jobs.spawn(async move { post_joined(&core, &actions).await; });
                            None
                        }
                        _ => None,
                    };
                    if let Some(notice) = notice {
                        let actions = actions.clone();
                        jobs.spawn(async move { let _ = actions.notice(notice, Vec::new(), None, 0, None).await; });
                    }
                    clipboard_policy_event(&core, &event);
                },
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    for device in core.paired_devices() { core.cancel_automatic_clipboard(&device); }
                }
            }
        }
        if sync_requests
            && interactive
            && request_job.is_none()
            && let Some(mut state) = requests.take()
        {
            let core = core.clone();
            let actions = actions.clone();
            request_job = Some(Box::pin(async move {
                state.sync(&core, &actions).await;
                state
            }));
        }
        if let Some(child) = window.as_mut() {
            match child.try_wait() {
                Ok(Some(_)) => window = None,
                Ok(None) => {}
                Err(error) => eprintln!("pneud: window status: {error}"),
            }
        }
        let request = core.window_request_with_activation().0;
        if interactive && request != last_request {
            last_request = request;
            if let Some(child) = window.as_ref() {
                if let Some(pid) = child.id() {
                    // The tray click gives the daemon foreground rights; pass
                    // them to the retained child before it presents this request.
                    unsafe {
                        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid);
                    }
                }
            } else {
                match super::window_process::launch(request, None) {
                    Ok(child) => window = Some(child),
                    Err(error) => eprintln!("pneud: window unavailable: {error:#}"),
                }
            }
        }
        if update_tray && let Some(tray) = &tray {
            tray.update(core.ui_snapshot(), core.config());
        }
    }
    jobs.abort_all();
    while jobs.join_next().await.is_some() {}
    if let Some(mut child) = window {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
    if let Some(watcher) = watcher {
        watcher.shutdown().await;
    }
    if let Some(tray) = tray {
        tray.shutdown().await;
    }
    core.close_pairing().await;
    Ok(())
}
/// "{device} joined" for each device another of your devices added.
async fn post_joined(core: &Core, actions: &DesktopActions) {
    for joined in super::window_setup::joined(core).await {
        let result = actions
            .notice(joined.notice.clone(), Vec::new(), None, 0, None)
            .await;
        joined.posted(core, result).await;
    }
}
pub(crate) fn clipboard_policy_event(core: &Core, event: &Event) {
    match event {
        Event::ConnectionChanged {
            device,
            connected: false,
        }
        | Event::PhonePaused {
            device,
            paused: true,
        } => {
            if !core.connected_devices().contains(device) || core.phone_paused(device) == Some(true)
            {
                core.cancel_automatic_clipboard(device);
            }
        }
        Event::ConfigChanged if !core.config().clipboard_sync_to_phone => {
            for device in core.paired_devices() {
                core.cancel_automatic_clipboard(&device);
            }
        }
        _ => {}
    }
}
