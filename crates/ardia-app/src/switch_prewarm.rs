use std::collections::HashMap;
use std::time::{Duration, Instant};

use ardia_engine::{EngineBackend, EngineTabId};
use ardia_state::{TabId, WindowId};

use crate::coordinator::AppCoordinator;

pub const SWITCH_PREWARM_ENV: &str = "ARDIA_SWITCH_PREWARM";
pub const WAKE_FRAMES: &str = "wakeFrames";
pub const WAKE_GAP: Duration = Duration::from_millis(100);

pub fn turned_off(value: Option<&str>) -> bool {
    matches!(value, Some("off" | "0" | "false"))
}

#[derive(Default)]
pub struct Wakes {
    on: bool,
    last: HashMap<WindowId, Instant>,
}

impl Wakes {
    pub fn new(on: bool) -> Wakes {
        Wakes {
            on,
            last: HashMap::new(),
        }
    }

    pub fn at_launch(backend: EngineBackend, env: &dyn Fn(&str) -> Option<String>) -> Wakes {
        Wakes::new(backend == EngineBackend::Mac && !turned_off(env(SWITCH_PREWARM_ENV).as_deref()))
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

    fn wake_calls(engine: &ardia_engine::MockBrowserEngine, page: EngineTabId) -> usize {
        engine
            .page_calls(page)
            .iter()
            .filter(|(kind, frame, json)| kind == "wakeFrames" && frame.is_empty() && json == "{}")
            .count()
    }

    fn wakes(world: &World, tab: &TabId) -> usize {
        wake_calls(&world.engine, world.engine_tab(tab))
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
    fn a_named_page_without_a_live_engine_tab_is_passed_over_on_the_same_press() {
        let world = world(1);
        let window = window_of(&world, &world.front);
        let front = world.front.clone();
        let other = world.hidden[0].clone();
        let front_page = world.engine_tab(&front);
        assert_eq!(
            world.app.bridge.lock().tabs.remove_left(&front),
            Some(front_page)
        );
        let _clock = held_clock(&world);
        press(&world, &window, &[front, other.clone()]);
        assert_eq!(wake_calls(&world.engine, front_page), 0);
        assert_eq!(
            wakes(&world, &other),
            1,
            "the next named page takes the wake on that press"
        );
    }

    const LAUNCH_CASE: &str = "ARDIA_SWITCH_PREWARM_TEST_LAUNCH";

    #[test]
    fn a_launched_app_wakes_pages_only_on_the_mac_engine_and_not_with_the_switch_off() {
        for (backend, setting, woken) in [
            ("Mac", None, 1),
            ("Mac", Some("off"), 0),
            ("Linux", None, 0),
            ("Windows", None, 0),
        ] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args([
                    "--exact",
                    "switch_prewarm::tests::a_press_in_an_app_launched_in_a_child_process",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env(LAUNCH_CASE, backend)
                .env_remove("ARDIA_SWITCH_PREWARM");
            if let Some(setting) = setting {
                child.env("ARDIA_SWITCH_PREWARM", setting);
            }
            let output = child.output().unwrap();
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(output.status.success(), "{text}");
            assert!(
                text.contains(&format!("{LAUNCH_CASE}={backend} woke {woken}\n")),
                "{backend} with ARDIA_SWITCH_PREWARM={setting:?}: {text}"
            );
        }
    }

    #[test]
    fn a_press_in_an_app_launched_in_a_child_process() {
        let Ok(backend) = std::env::var(LAUNCH_CASE) else {
            return;
        };
        let reported = match backend.as_str() {
            "Mac" => EngineBackend::Mac,
            "Linux" => EngineBackend::Linux,
            "Windows" => EngineBackend::Windows,
            other => panic!("no engine named {other}"),
        };
        let store = Arc::new(ardia_state::BrowserStore::in_memory(
            ardia_state::BrowserState::from_session(
                ardia_state::persistence::session::SessionData::fresh(Default::default()),
                ardia_state::store::now_ms(),
            ),
            ardia_state::ids::IdGen::with_launch("prewarm"),
        ));
        let engine = Arc::new(ardia_engine::MockBrowserEngine::started().reporting(reported));
        let app = AppCoordinator::new(
            store,
            engine.clone(),
            crate::coordinator::CoordinatorConfig {
                scratch: true,
                ..Default::default()
            },
        );
        app.set_waker(|| {});
        app.start();
        let window = app.store().snapshot().window_order[0].clone();
        let tab = app
            .dispatch_action(Action::NewTab {
                window: window.clone(),
                tab: NewTab {
                    url: Some("https://launched.example/".into()),
                    ..NewTab::default()
                },
            })
            .expect("the tab opens")
            .tab
            .expect("a tab id");
        for _ in 0..12 {
            if app.pump().rounds == 0 {
                break;
            }
        }
        let page = app.engine_tab(&tab).expect("the page is live");
        ardia_ui::UiHost::wake_shown_page(app.as_ref(), &window, std::slice::from_ref(&tab));
        println!("{LAUNCH_CASE}={backend} woke {}", wake_calls(&engine, page));
    }

    #[test]
    fn the_launch_reads_ardia_switch_prewarm_and_wakes_only_the_mac_engine() {
        let window = WindowId::new("w-launch");
        let now = Instant::now();
        let on = |backend, env: &dyn Fn(&str) -> Option<String>| {
            Wakes::at_launch(backend, env).due(&window, now)
        };
        assert!(on(EngineBackend::Mac, &|_| None));
        assert!(!on(EngineBackend::Mac, &launched_with_off));
        assert!(
            on(EngineBackend::Mac, &|name| {
                (name != "ARDIA_SWITCH_PREWARM").then(|| "off".to_owned())
            }),
            "only that name is read"
        );
        for backend in [
            EngineBackend::Linux,
            EngineBackend::Windows,
            EngineBackend::Mock,
        ] {
            assert!(!on(backend, &|_| None), "{backend:?}");
        }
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
