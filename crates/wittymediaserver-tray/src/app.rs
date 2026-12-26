// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The window code: draws the icon and the menu with `tray-icon`, and gives what is chosen to the [`Driver`]. It
//! decides nothing. Compiled only with the `gui` feature, and checked on CI by building, not by running.
//!
//! * Windows and macOS: an event loop from `winit` runs on the main thread and sleeps until an event arrives.
//! * Linux and the BSDs: the StatusNotifierItem backend keeps its own thread, so the main thread just blocks on a
//!   channel. No GTK, and no system packages to install to build it. A desktop needs a status notifier host (KDE has
//!   one; GNOME needs its AppIndicator extension).

use std::{process::ExitCode, sync::Arc};

use clap::Parser;
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

use crate::{
    desktop,
    driver::{Cli, Driver, Ui},
    icon::{self, Look},
    launcher::Post,
    machine::Event,
    menu::{Item, Model, Row},
    single,
    stop::StopReason,
};

/// The pixels the icon is drawn at on each system.
const ICON_SIZE: u32 = if cfg!(target_os = "macos") {
    44
} else if cfg!(windows) {
    32
} else {
    64
};

/// The tray icon and its menu.
pub struct TrayUi {
    tray: Option<TrayIcon>,
    shown: Option<Model>,
    quit: bool,
}

impl TrayUi {
    fn new() -> TrayUi {
        TrayUi { tray: None, shown: None, quit: false }
    }

    fn menu(model: &Model) -> Option<Menu> {
        let menu = Menu::new();
        for row in &model.rows {
            match row {
                Row::Status(text) => menu.append(&MenuItem::new(text, false, None)).ok()?,
                Row::Separator => menu.append(&PredefinedMenuItem::separator()).ok()?,
                Row::Action { item, label, enabled, checked: None, .. } => {
                    menu.append(&MenuItem::with_id(item.id(), label, *enabled, None)).ok()?
                }
                Row::Action { item, label, enabled, checked: Some(on), .. } => {
                    menu.append(&CheckMenuItem::with_id(item.id(), label, *enabled, *on, None)).ok()?
                }
            }
        }
        Some(menu)
    }

    fn icon(active: bool) -> Option<Icon> {
        let picture = icon::draw(ICON_SIZE, Look::of(active, cfg!(target_os = "macos")));
        Icon::from_rgba(picture.rgba, picture.width, picture.height).ok()
    }
}

impl Ui for TrayUi {
    fn show(&mut self, model: &Model) {
        if self.shown.as_ref() == Some(model) {
            return;
        }
        let Some(menu) = Self::menu(model) else { return };
        let active_changed = self.shown.as_ref().is_none_or(|m| m.active != model.active);
        match &self.tray {
            Some(tray) => {
                tray.set_menu(Some(Box::new(menu)));
                let _ = tray.set_tooltip(Some(&model.tooltip));
                if active_changed && let Some(icon) = Self::icon(model.active) {
                    #[cfg(target_os = "macos")]
                    let _ = tray.set_icon_templated(Some(icon));
                    #[cfg(not(target_os = "macos"))]
                    let _ = tray.set_icon(Some(icon));
                }
            }
            None => {
                let mut builder = TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip(&model.tooltip);
                if let Some(icon) = Self::icon(model.active) {
                    #[cfg(target_os = "macos")]
                    {
                        builder = builder.with_icon_templated(icon);
                    }
                    #[cfg(not(target_os = "macos"))]
                    {
                        builder = builder.with_icon(icon);
                    }
                }
                match builder.build() {
                    Ok(tray) => self.tray = Some(tray),
                    Err(e) => eprintln!("The tray icon couldn't be made: {e}"),
                }
            }
        }
        self.shown = Some(model.clone());
    }

    fn quit(&mut self) {
        self.quit = true;
    }
}

/// Reads the options, and tells a person who can't see this app's error output what's wrong with them.
fn cli() -> Option<Cli> {
    let cli = Cli::parse();
    if let Err(e) = cli.place() {
        eprintln!("{e}");
        if !desktop::headless() {
            let _ = desktop::ask("WittyMediaServer can't start", &e.to_string(), &["OK"]);
        }
        return None;
    }
    Some(cli)
}

/// Runs the app.
pub fn main() -> ExitCode {
    if single::in_the_servers_place(std::env::var_os(single::STARTED_BY_TRAY).as_deref()) {
        eprintln!(
            "This is the WittyMediaServer app, not the server program. The package is damaged: install it again."
        );
        return ExitCode::from(single::EXIT_NOT_THE_SERVER);
    }
    let Some(cli) = cli() else { return ExitCode::from(2) };
    // Before anything is registered with the system. Kept until the app ends.
    let Some(_only) = single::begin(&cli) else { return ExitCode::SUCCESS };
    run(cli)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn run(cli: Cli) -> ExitCode {
    use winit::{
        application::ApplicationHandler,
        event::WindowEvent,
        event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
        window::WindowId,
    };

    struct App {
        driver: Driver<TrayUi>,
        started: bool,
    }
    impl ApplicationHandler<Event> for App {
        fn resumed(&mut self, _: &ActiveEventLoop) {
            // The tray icon is made once the loop is running, as macOS wants.
            if !std::mem::replace(&mut self.started, true) {
                self.driver.handle(Event::Boot { start: self.driver.start_on_open() });
            }
        }
        fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
            self.driver.handle(event);
            if self.driver.ui().quit {
                event_loop.exit();
            }
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
        fn exiting(&mut self, _: &ActiveEventLoop) {
            // Quit has stopped the server already; closed by the desktop has not.
            self.driver.shutdown(StopReason::TrayClosed);
        }
    }

    #[cfg(target_os = "macos")]
    let mut builder = {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        let mut b = EventLoop::<Event>::with_user_event();
        b.with_activation_policy(ActivationPolicy::Accessory); // a menu-bar icon, no Dock icon
        b.with_activate_ignoring_other_apps(false); // what the person is typing in stays in front
        b
    };
    #[cfg(not(target_os = "macos"))]
    let mut builder = EventLoop::<Event>::with_user_event();
    let Ok(event_loop) = builder.build() else { return ExitCode::from(1) };
    event_loop.set_control_flow(ControlFlow::Wait);

    let proxy = event_loop.create_proxy();
    let post: Post = {
        let proxy = proxy.clone();
        Arc::new(move |e| {
            let _ = proxy.send_event(e);
        })
    };
    let menu_post = post.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        if let Some(item) = Item::from_id(e.id.as_ref()) {
            menu_post(Event::Menu(item));
        }
    })));
    let Ok(driver) = Driver::new(cli, crate::VERSION, TrayUi::new(), post) else { return ExitCode::from(2) };
    let mut app = App { driver, started: false };
    match event_loop.run_app(&mut app) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::from(1),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn run(cli: Cli) -> ExitCode {
    let (tx, rx) = std::sync::mpsc::channel::<Event>();
    let tx = std::sync::Mutex::new(tx);
    let post: Post = Arc::new(move |e| {
        if let Ok(tx) = tx.lock() {
            let _ = tx.send(e);
        }
    });
    let menu_post = post.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        if let Some(item) = Item::from_id(e.id.as_ref()) {
            menu_post(Event::Menu(item));
        }
    })));
    let Ok(mut driver) = Driver::new(cli, crate::VERSION, TrayUi::new(), post) else { return ExitCode::from(2) };
    let start = driver.start_on_open();
    driver.handle(Event::Boot { start });
    while !driver.ui().quit {
        // Blocks until something happens: no timer, no polling.
        let Ok(event) = rx.recv() else { break };
        driver.handle(event);
    }
    driver.shutdown(StopReason::TrayClosed);
    ExitCode::SUCCESS
}
