//! Updating from the GitHub releases through Velopack, the way plates does it: a look 30s after
//! the app starts and every 6 hours, a download in the background, and an install that restarts
//! the app. main.rs decides when an install runs: from the window's or the tray's button, by
//! itself while nobody is looking, or as the app quits.
//! (pattern read in plates, src/plates/src/updates.rs)

use std::time::Duration;

use gpui_kit::*;
use velopack::{UpdateCheck, UpdateManager, VelopackAsset, sources::GithubSource};

use swipe_engine::autostart::BACKGROUND_ARG;

/// The repository whose releases the app updates from.
const REPOSITORY: &str = "https://github.com/xiprox/win-desktop-swipe";

/// How long after start the first look waits, so it doesn't compete with patching Explorer.
const FIRST_LOOK: Duration = Duration::from_secs(30);

/// How often the app looks again. A look spends a request or a few against the limit GitHub's
/// API puts on an address without a token, so a look every 6 hours stays far inside it.
const LOOK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// Velopack's requests have no time limit of their own, so a request that stalls, as after the
/// PC sleeps or changes networks, would leave the state at Checking or Downloading for good.
const LOOK_LIMIT: Duration = Duration::from_secs(2 * 60);
const DOWNLOAD_LIMIT: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// This copy sits outside Velopack's layout, such as a build run from target\release.
    NotInstalled,
    /// No look has finished yet.
    Idle,
    Checking,
    UpToDate,
    Failed,
    /// Downloading the version named, such as "0.3.0".
    Downloading(String),
    /// The version named is downloaded and waits to be installed.
    Ready(String),
    Installing,
}

/// How an install ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Install {
    /// The app starts again with its window open: you clicked to update.
    Restart,
    /// The app starts again in the tray: nobody was looking.
    RestartInBackground,
    /// The app doesn't start again: it was quitting anyway.
    OnQuit,
}

/// Velopack's updater has started and waits for the app to quit, which main.rs does when it
/// hears this.
pub struct ReadyToQuit;

pub struct Updates {
    manager: Option<UpdateManager>,
    /// The version that runs, such as "0.2.0".
    pub version: String,
    pub state: State,
    /// The downloaded package, while the state is `Ready`.
    ready: Option<VelopackAsset>,
}

impl EventEmitter<ReadyToQuit> for Updates {}

impl Updates {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let manager = match UpdateManager::new(GithubSource::new(REPOSITORY, None, false), None, None)
        {
            Ok(manager) => Some(manager),
            Err(velopack::Error::NotInstalled(_)) => None,
            Err(e) => {
                eprintln!("couldn't set up updates: {e}");
                None
            }
        };
        let version = manager.as_ref().map_or_else(
            || env!("CARGO_PKG_VERSION").to_string(),
            UpdateManager::get_current_version_as_string,
        );
        let ready = manager
            .as_ref()
            .and_then(UpdateManager::get_update_pending_restart);
        let state = match (&manager, &ready) {
            (None, _) => State::NotInstalled,
            (Some(_), Some(asset)) => State::Ready(asset.Version.clone()),
            (Some(_), None) => State::Idle,
        };
        if manager.is_some() {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(FIRST_LOOK).await;
                while this.update(cx, |this, cx| this.check(cx)).is_ok() {
                    cx.background_executor().timer(LOOK_EVERY).await;
                }
            })
            .detach();
        }
        Updates {
            manager,
            version,
            state,
            ready,
        }
    }

    pub fn is_ready(&self) -> bool {
        matches!(self.state, State::Ready(_))
    }

    /// Whether a look can start now: not while one runs, or an update downloads, waits, or
    /// installs.
    pub fn can_check(&self) -> bool {
        self.manager.is_some()
            && matches!(self.state, State::Idle | State::UpToDate | State::Failed)
    }

    /// Looks for a newer release, and downloads one it finds.
    pub fn check(&mut self, cx: &mut Context<Self>) {
        if !self.can_check() {
            return;
        }
        let Some(manager) = self.manager.clone() else {
            return;
        };
        self.settle(State::Checking, None, cx);
        cx.spawn(async move |this, cx| {
            // Velopack's calls block on the network, so they run off the UI thread. A call that
            // runs out of time keeps its thread until its request ends, and the look fails.
            let looked = {
                let manager = manager.clone();
                cx.background_executor()
                    .spawn(async move { manager.check_for_updates() })
                    .with_timeout(LOOK_LIMIT, cx.background_executor())
                    .await
            };
            let info = match looked {
                Ok(Ok(UpdateCheck::UpdateAvailable(info))) => info,
                Ok(Ok(UpdateCheck::NoUpdateAvailable | UpdateCheck::RemoteIsEmpty)) => {
                    this.update(cx, |this, cx| this.settle(State::UpToDate, None, cx))
                        .ok();
                    return;
                }
                Ok(Err(e)) => {
                    eprintln!("couldn't look for an update: {e}");
                    this.update(cx, |this, cx| this.settle(State::Failed, None, cx))
                        .ok();
                    return;
                }
                Err(_) => {
                    eprintln!("looking for an update took longer than {LOOK_LIMIT:?}");
                    this.update(cx, |this, cx| this.settle(State::Failed, None, cx))
                        .ok();
                    return;
                }
            };
            let version = info.TargetFullRelease.Version.clone();
            this.update(cx, |this, cx| {
                this.settle(State::Downloading(version.clone()), None, cx)
            })
            .ok();
            let downloaded = cx
                .background_executor()
                .spawn(async move {
                    manager
                        .download_updates(&info, None)
                        .map(|()| info.TargetFullRelease.clone())
                })
                .with_timeout(DOWNLOAD_LIMIT, cx.background_executor())
                .await;
            this.update(cx, |this, cx| match downloaded {
                Ok(Ok(asset)) => this.settle(State::Ready(version), Some(asset), cx),
                Ok(Err(e)) => {
                    eprintln!("couldn't download {version}: {e}");
                    this.settle(State::Failed, None, cx);
                }
                Err(_) => {
                    eprintln!("downloading {version} took longer than {DOWNLOAD_LIMIT:?}");
                    this.settle(State::Failed, None, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Starts Velopack's updater on the ready update. The updater waits for the app to quit,
    /// installs, and, unless `how` is `OnQuit`, starts the app again. Once it has started, this
    /// emits `ReadyToQuit`.
    pub fn install(&mut self, how: Install, cx: &mut Context<Self>) {
        let (Some(manager), Some(asset)) = (self.manager.clone(), self.ready.clone()) else {
            return;
        };
        self.state = State::Installing;
        cx.notify();
        let restart = how != Install::OnQuit;
        let args: Vec<String> = if how == Install::RestartInBackground {
            vec![BACKGROUND_ARG.to_string()]
        } else {
            Vec::new()
        };
        // Velopack starts its updater with CreateProcessW, which can pump the window's messages
        // and let GPUI run work while a click still holds its state, so it starts off the click.
        // (read in plates, src/plates/src/updates.rs, Updates::install)
        cx.spawn(async move |this, cx| {
            let started = cx
                .background_executor()
                .spawn(async move { manager.wait_exit_then_apply_updates(&asset, true, restart, args) })
                .await;
            this.update(cx, |this, cx| match started {
                Ok(()) => cx.emit(ReadyToQuit),
                Err(e) => {
                    eprintln!("couldn't start the update: {e}");
                    this.settle(State::Failed, None, cx);
                    // Quitting was asked for either way.
                    if how == Install::OnQuit {
                        cx.emit(ReadyToQuit);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn settle(&mut self, state: State, ready: Option<VelopackAsset>, cx: &mut Context<Self>) {
        self.state = state;
        self.ready = ready;
        cx.notify();
    }
}
