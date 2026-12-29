//! What KWin knows: the window in front, the lock keys, and whether anybody is
//! there. KWin tells the first two only to programs whose menu entry asks for
//! it in X-KDE-Wayland-Interfaces, see packaging/linux/hixlamp.desktop.

use crate::app::{AWAY, CAPS, NUM, SCROLL};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wayland_client::backend::ObjectId;
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{self, ExtIdleNotificationV1},
    ext_idle_notifier_v1::{self, ExtIdleNotifierV1},
};
use wayland_protocols_plasma::keystate::client::org_kde_kwin_keystate::{self, OrgKdeKwinKeystate};
use wayland_protocols_plasma::plasma_window_management::client::{
    org_kde_plasma_window::{self, OrgKdePlasmaWindow},
    org_kde_plasma_window_management::{self, OrgKdePlasmaWindowManagement},
};

#[derive(Clone, Copy, Debug, Default)]
pub struct Facts {
    /// Process id of the window in front.
    pub front: Option<u32>,
    /// `None` until KWin has told.
    pub locks: Option<u16>,
    pub away: bool,
}

/// Keeps the facts up to date in a thread of its own.
pub fn watch() -> Arc<Mutex<Facts>> {
    let facts = Arc::new(Mutex::new(Facts::default()));
    let shared = facts.clone();
    std::thread::spawn(move || {
        loop {
            if let Err(error) = follow(&shared) {
                eprintln!("hixlamp: Wayland: {error}");
            }
            // KWin was restarted, or there is none
            *shared.lock().unwrap() = Facts::default();
            std::thread::sleep(Duration::from_secs(5));
        }
    });
    facts
}

fn follow(facts: &Arc<Mutex<Facts>>) -> Result<(), Box<dyn std::error::Error>> {
    let connection = Connection::connect_to_env()?;
    let mut queue = connection.new_event_queue();
    connection.display().get_registry(&queue.handle(), ());
    let mut state = State { facts: facts.clone(), windows: HashMap::new(), seat: None, idle: None };
    loop {
        queue.blocking_dispatch(&mut state)?;
    }
}

#[derive(Default)]
struct Window {
    pid: u32,
    active: bool,
}

struct State {
    facts: Arc<Mutex<Facts>>,
    windows: HashMap<ObjectId, Window>,
    seat: Option<wl_seat::WlSeat>,
    idle: Option<ExtIdleNotifierV1>,
}

impl State {
    fn windows_changed(&self) {
        let front = self.windows.values().find(|window| window.active && window.pid != 0);
        self.facts.lock().unwrap().front = front.map(|window| window.pid);
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        let wl_registry::Event::Global { name, interface, version } = event else {
            return;
        };
        match interface.as_str() {
            "org_kde_kwin_keystate" => {
                let keys: OrgKdeKwinKeystate = registry.bind(name, version.min(4), queue, ());
                keys.fetchStates();
            }
            "org_kde_plasma_window_management" => {
                let _: OrgKdePlasmaWindowManagement = registry.bind(name, version.min(16), queue, ());
            }
            "wl_seat" if state.seat.is_none() => {
                state.seat = Some(registry.bind(name, 1, queue, ()));
            }
            "ext_idle_notifier_v1" => {
                state.idle = Some(registry.bind(name, version.min(2), queue, ()));
            }
            _ => return,
        }
        // Needs both, and they can come in any order
        if matches!(interface.as_str(), "wl_seat" | "ext_idle_notifier_v1")
            && let (Some(seat), Some(idle)) = (&state.seat, &state.idle)
        {
            let after = AWAY.as_millis() as u32;
            // The second version isn't held up by a playing film
            if idle.version() >= 2 {
                idle.get_input_idle_notification(after, seat, queue, ());
            } else {
                idle.get_idle_notification(after, seat, queue, ());
            }
        }
    }
}

impl Dispatch<OrgKdeKwinKeystate, ()> for State {
    fn event(
        state: &mut Self,
        _: &OrgKdeKwinKeystate,
        event: org_kde_kwin_keystate::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let org_kde_kwin_keystate::Event::StateChanged { key, state: value } = event else {
            return;
        };
        const LOCKED: u32 = 2;
        let Some(light) = [CAPS, NUM, SCROLL].get(key as usize) else {
            return;
        };
        let mut facts = state.facts.lock().unwrap();
        let locks = facts.locks.unwrap_or(0);
        facts.locks = Some(if value == LOCKED { locks | light } else { locks & !light });
    }
}

impl Dispatch<OrgKdePlasmaWindowManagement, ()> for State {
    fn event(
        state: &mut Self,
        management: &OrgKdePlasmaWindowManagement,
        event: org_kde_plasma_window_management::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        use org_kde_plasma_window_management::Event;
        let window = match event {
            Event::Window { id } => management.get_window(id, queue, ()),
            Event::WindowWithUuid { uuid, .. } => management.get_window_by_uuid(uuid, queue, ()),
            _ => return,
        };
        state.windows.insert(window.id(), Window::default());
    }
}

impl Dispatch<OrgKdePlasmaWindow, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &OrgKdePlasmaWindow,
        event: org_kde_plasma_window::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use org_kde_plasma_window::Event;
        const ACTIVE: u32 = 1;
        let window = state.windows.entry(proxy.id()).or_default();
        match event {
            Event::PidChanged { pid } => window.pid = pid,
            Event::StateChanged { flags } => window.active = flags & ACTIVE != 0,
            Event::Unmapped => {
                state.windows.remove(&proxy.id());
                if proxy.version() >= 4 {
                    proxy.destroy();
                }
            }
            _ => return,
        }
        state.windows_changed();
    }
}

impl Dispatch<ExtIdleNotificationV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let away = matches!(event, ext_idle_notification_v1::Event::Idled);
        state.facts.lock().unwrap().away = away;
    }
}

impl Dispatch<ExtIdleNotifierV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ExtIdleNotifierV1,
        _: ext_idle_notifier_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        _: &mut Self,
        _: &wl_seat::WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
