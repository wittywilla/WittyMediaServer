// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Windows service mode (SYS-296, SET-271). The installer registers the server with `--windows-service` first, so
//! the program never guesses from who started it. Then Windows' service manager runs it: it hears Stop and Shutdown
//! and ends the server the way Ctrl+C does, and its exit code goes back to the service manager.
//!
//! A restart an administrator asks for can't start the program again here, as the service manager has to own the
//! process. So it ends the service with [`RESTART`], and the service's recovery rule starts it again. The installer
//! sets that rule, with "on stops with errors" on (`sc failureflag <name> 1`).

use std::{process::ExitCode, sync::OnceLock, time::Duration};
use windows_service::{
    service::{ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType},
    service_control_handler::{self, ServiceControlHandlerResult, ServiceStatusHandle},
    service_dispatcher,
};

/// What the installer registers the server as.
pub const NAME: &str = "WittyMediaServer";

/// The service-specific exit code for a restart that was asked for. Not zero, so the recovery rule applies.
pub const RESTART: u32 = 3;

/// Told when the service manager asks the server to stop.
static STOP: tokio::sync::Notify = tokio::sync::Notify::const_new();
/// Why it was asked to stop, for the log.
static WHY: OnceLock<&'static str> = OnceLock::new();
static STATUS: OnceLock<ServiceStatusHandle> = OnceLock::new();

/// Runs the server as a service. Only the service manager can start one, so from anywhere else this says so.
pub fn run() -> ExitCode {
    match service_dispatcher::start(NAME, entry) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let why = std::error::Error::source(&error).map_or_else(|| error.to_string(), ToString::to_string);
            eprintln!("--windows-service is for Windows' service manager, and it didn't start this: {why}");
            ExitCode::FAILURE
        }
    }
}

/// Done when the service manager asks the server to stop; says why, in the log.
pub async fn stop_asked() {
    STOP.notified().await;
    tracing::info!("{}, so the server stops", WHY.get().copied().unwrap_or("the Windows service was stopped"));
}

/// The service's entry, which the service manager calls on a thread of its own. Its arguments are what the service was
/// started with by hand (`sc start <name> ...`), which the server doesn't take: its own are on its command line.
extern "system" fn entry(_count: u32, _arguments: *mut *mut u16) {
    serve();
}

fn serve() {
    let handler = |control| match control {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = WHY.set(if control == ServiceControl::Shutdown {
                "Windows told its services to stop, as it shuts down"
            } else {
                "the Windows service was stopped"
            });
            report(ServiceState::StopPending, ServiceExitCode::NO_ERROR, Duration::from_secs(30));
            STOP.notify_one();
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    };
    let Ok(handle) = service_control_handler::register(NAME, handler) else { return };
    let _ = STATUS.set(handle);
    // Its command line is read once the service manager can be told it's wrong: it ends with 2, as a misspelt
    // command does, instead of never answering.
    let cli = match <crate::Cli as clap::Parser>::try_parse() {
        Ok(cli) => cli,
        Err(_) => {
            report(ServiceState::Stopped, ServiceExitCode::ServiceSpecific(2), Duration::ZERO);
            return;
        }
    };
    report(ServiceState::Running, ServiceExitCode::NO_ERROR, Duration::ZERO);
    let exit = match crate::run(cli) {
        Ok(crate::Ended::Stopped) => ServiceExitCode::NO_ERROR,
        Ok(crate::Ended::Restart | crate::Ended::Updated) => {
            // New files or a new port: the service manager owns the process, so its recovery rule starts it again.
            tracing::info!("the service stops, for its recovery rule to start it again");
            ServiceExitCode::ServiceSpecific(RESTART)
        }
        Err(error) => {
            tracing::error!("{error}");
            ServiceExitCode::ServiceSpecific(u32::from(error.code()))
        }
    };
    report(ServiceState::Stopped, exit, Duration::ZERO);
}

/// Tells the service manager where the service is. While it runs, it takes Stop and Shutdown.
fn report(state: ServiceState, exit_code: ServiceExitCode, wait_hint: Duration) {
    let Some(handle) = STATUS.get() else { return };
    let controls_accepted = if state == ServiceState::Running {
        ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
    } else {
        ServiceControlAccept::empty()
    };
    let status = ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted,
        exit_code,
        checkpoint: 0,
        wait_hint,
        process_id: None,
    };
    if let Err(error) = handle.set_service_status(status) {
        tracing::warn!(%error, "the service manager wasn't told where the service is");
    }
}
