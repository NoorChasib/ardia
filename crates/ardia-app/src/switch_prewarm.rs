use std::collections::HashMap;
use std::time::{Duration, Instant};

use ardia_engine::EngineTabId;
use ardia_state::{TabId, WindowId};

use crate::coordinator::AppCoordinator;

pub const PREWARM_ENV: &str = "ARDIA_SWITCH_PREWARM";
pub const WAKE_FRAMES: &str = "wakeFrames";
pub const WAKE_GAP: Duration = Duration::from_millis(100);

pub fn turned_off(value: Option<&str>) -> bool {
    matches!(value, Some("off" | "0" | "false"))
}

pub struct Wakes {
    on: bool,
    last: HashMap<WindowId, Instant>,
}

impl Default for Wakes {
    fn default() -> Self {
        Wakes::from_env(&|name| std::env::var(name).ok())
    }
}

impl Wakes {
    pub fn new(on: bool) -> Wakes {
        Wakes {
            on,
            last: HashMap::new(),
        }
    }

    pub fn from_env(env: &dyn Fn(&str) -> Option<String>) -> Wakes {
        Wakes::new(!turned_off(env(PREWARM_ENV).as_deref()))
    }

    pub fn due(&self, window: &WindowId, now: Instant) -> bool {
        self.on
            && self
                .last
                .get(window)
                .is_none_or(|last| now.saturating_duration_since(*last) >= WAKE_GAP)
    }

    pub fn note(&mut self, window: &WindowId, now: Instant) {
        self.last
            .retain(|_, last| now.saturating_duration_since(*last) < WAKE_GAP);
        self.last.insert(window.clone(), now);
    }
}

impl AppCoordinator {
    pub(crate) fn prewarm_switch(&self, window: &WindowId, shown: &[TabId]) {
        let now = self.clock_now();
        if !self.bridge.lock().switch_prewarms.due(window, now) {
            return;
        }
        let Some(page) = self.page_to_wake(window, shown) else {
            return;
        };
        let Some(engine) = self.engine() else {
            return;
        };
        self.bridge.lock().switch_prewarms.note(window, now);
        if let Err(problem) = engine.call_page(page, WAKE_FRAMES, "{}") {
            log::debug!("the switch prewarm didn't reach {page}: {problem}");
        }
    }

    fn page_to_wake(&self, window: &WindowId, shown: &[TabId]) -> Option<EngineTabId> {
        let state = self.store.snapshot();
        shown
            .iter()
            .filter(|tab| {
                !crate::webkit::page::has(tab)
                    && state.tab(tab.as_str()).is_some_and(|listed| {
                        listed.window_id == *window
                            && crate::scroll_zoom::runs_page_script(&listed.url)
                    })
            })
            .find_map(|tab| self.engine_tab(tab))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use ardia_state::actions::{Action, NewTab};
    use ardia_state::model::Orientation;
    use ardia_state::windows::WindowKind;

    use super::*;
    use crate::tab_lifecycle::tests::World;

    fn world(hidden: usize) -> World {
        let world = World::new(hidden);
        world.app.bridge.lock().switch_prewarms = Wakes::new(true);
        world
    }

    fn launched_with_off(name: &str) -> Option<String> {
        (name == "ARDIA_SWITCH_PREWARM").then(|| "off".to_owned())
    }

    fn window_of(world: &World, tab: &TabId) -> WindowId {
        world
            .app
            .store()
            .snapshot()
            .tab(tab.as_str())
            .expect("the tab is listed")
            .window_id
            .clone()
    }

    fn wakes(world: &World, tab: &TabId) -> usize {
        world
            .engine
            .page_calls(world.engine_tab(tab))
            .iter()
            .filter(|(kind, frame, json)| kind == "wakeFrames" && frame.is_empty() && json == "{}")
            .count()
    }

    fn press(world: &World, window: &WindowId, shown: &[TabId]) {
        ardia_ui::UiHost::wake_shown_page(world.app.as_ref(), window, shown);
    }

    fn open(world: &World, window: &WindowId, url: &str) -> TabId {
        let tab = world
            .app
            .dispatch_action(Action::NewTab {
                window: window.clone(),
                tab: NewTab {
                    url: Some(url.into()),
                    ..NewTab::default()
                },
            })
            .expect("the tab opens")
            .tab
            .expect("a tab id");
        world.pump();
        tab
    }

    fn second_window(world: &World) -> (WindowId, TabId) {
        let window = world
            .app
            .dispatch_action(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: None,
                url: Some("https://second-window.example/".into()),
                frame: None,
            })
            .expect("the window opens")
            .window
            .expect("a window id");
        world.pump();
        let tab = world
            .app
            .store()
            .snapshot()
            .active_tab(window.as_str())
            .expect("the window's tab")
            .id
            .clone();
        assert!(
            world.app.engine_tab(&tab).is_some(),
            "the second window's page is live"
        );
        (window, tab)
    }

    fn held_clock(world: &World) -> Arc<Mutex<Instant>> {
        let at = Arc::new(Mutex::new(Instant::now()));
        let reading = at.clone();
        world
            .app
            .set_clock(move || *reading.lock().expect("the clock"));
        at
    }

    fn advance(clock: &Mutex<Instant>, millis: u64) {
        *clock.lock().expect("the clock") += Duration::from_millis(millis);
    }

    #[test]
    fn the_first_named_page_takes_the_wake_and_the_gap_covers_the_whole_window() {
        let world = world(1);
        let window = window_of(&world, &world.front);
        let front = world.front.clone();
        let other = world.hidden[0].clone();
        let clock = held_clock(&world);
        press(&world, &window, &[front.clone(), other.clone()]);
        assert_eq!((wakes(&world, &front), wakes(&world, &other)), (1, 0));
        advance(&clock, 99);
        press(&world, &window, &[other.clone(), front.clone()]);
        assert_eq!(
            (wakes(&world, &front), wakes(&world, &other)),
            (1, 0),
            "the gap is the window's, not the page's"
        );
        advance(&clock, 1);
        press(&world, &window, &[other.clone(), front.clone()]);
        assert_eq!((wakes(&world, &front), wakes(&world, &other)), (1, 1));
    }

    #[test]
    fn the_gap_is_100_ms_and_each_window_keeps_its_own() {
        let world = world(0);
        let first = window_of(&world, &world.front);
        let (second, second_page) = second_window(&world);
        let clock = held_clock(&world);
        press(&world, &first, std::slice::from_ref(&world.front));
        press(&world, &second, std::slice::from_ref(&second_page));
        assert_eq!(wakes(&world, &world.front), 1);
        assert_eq!(
            wakes(&world, &second_page),
            1,
            "a wake in one window leaves the other window's gap alone"
        );
        advance(&clock, 99);
        press(&world, &first, std::slice::from_ref(&world.front));
        assert_eq!(wakes(&world, &world.front), 1, "99 ms is inside the gap");
        advance(&clock, 1);
        press(&world, &first, std::slice::from_ref(&world.front));
        assert_eq!(wakes(&world, &world.front), 2, "100 ms is past it");
        assert_eq!(wakes(&world, &second_page), 1);
    }

    #[test]
    fn a_page_of_another_window_is_never_woken() {
        let world = world(0);
        let first = window_of(&world, &world.front);
        let (_, second_page) = second_window(&world);
        let _clock = held_clock(&world);
        press(&world, &first, std::slice::from_ref(&second_page));
        assert_eq!(
            (wakes(&world, &second_page), wakes(&world, &world.front)),
            (0, 0),
            "nothing stands in for a page the window doesn't have"
        );
        press(&world, &first, std::slice::from_ref(&world.front));
        assert_eq!(
            wakes(&world, &world.front),
            1,
            "the miss left the gap unused"
        );
    }

    #[test]
    fn a_page_without_page_script_is_passed_over_and_leaves_the_gap_unused() {
        let world = world(0);
        let window = window_of(&world, &world.front);
        let _clock = held_clock(&world);
        let settings = open(&world, &window, "chrome://version/");
        assert!(
            world.app.engine_tab(&settings).is_some(),
            "the chrome page is live, so only its address keeps the wake off it"
        );
        press(&world, &window, std::slice::from_ref(&settings));
        assert_eq!(wakes(&world, &settings), 0);

        world
            .app
            .dispatch_action(Action::SplitTabs {
                tabs: vec![settings.clone(), world.front.clone()],
                orientation: Orientation::Horizontal,
            })
            .expect("the split");
        world.pump();
        press(&world, &window, &[settings.clone(), world.front.clone()]);
        assert_eq!(wakes(&world, &settings), 0);
        assert_eq!(
            wakes(&world, &world.front),
            1,
            "the web pane beside it takes the wake at once"
        );
    }

    #[test]
    fn launched_with_the_switch_off_a_press_sends_nothing() {
        let world = world(0);
        let window = window_of(&world, &world.front);
        world.app.bridge.lock().switch_prewarms = Wakes::from_env(&launched_with_off);
        press(&world, &window, std::slice::from_ref(&world.front));
        assert_eq!(wakes(&world, &world.front), 0);
    }

    #[test]
    fn the_launch_setting_is_ardia_switch_prewarm() {
        let window = WindowId::new("w-launch");
        let now = Instant::now();
        assert!(!Wakes::from_env(&launched_with_off).due(&window, now));
        assert!(Wakes::from_env(&|_| None).due(&window, now));
        assert!(
            Wakes::from_env(&|name| (name != "ARDIA_SWITCH_PREWARM").then(|| "off".to_owned()))
                .due(&window, now),
            "only that name is read"
        );
    }

    #[test]
    fn only_off_zero_or_false_turn_the_prewarm_off() {
        for value in ["off", "0", "false"] {
            assert!(turned_off(Some(value)), "{value}");
        }
        for value in [None, Some(""), Some("on"), Some("1"), Some("OFF")] {
            assert!(!turned_off(value), "{value:?}");
        }
    }
}
