use ardia_engine::PageFrame;
use ardia_state::model::Orientation;
use ardia_state::{Action, PageUpdate, TabId};
use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext};

use super::support::{Browser, tab_row};
use crate::UiHost;
use crate::window::browser_window::displayed_page_ids_in;

type Woken = Vec<(ardia_state::WindowId, Vec<TabId>)>;

fn empty_sidebar(browser: &Browser, cx: &mut TestAppContext) -> gpui::Point<gpui::Pixels> {
    browser.settle_rows(cx);
    browser
        .bounds(cx, "sidebar-empty")
        .expect("the sidebar has empty space below its rows")
        .center()
}

fn page_view(raw: usize) -> Option<ardia_engine::NativeViewHandle> {
    Some(ardia_engine::NativeViewHandle(raw as *mut std::ffi::c_void))
}

fn left_click(browser: &Browser, cx: &mut TestAppContext, at: gpui::Point<gpui::Pixels>) {
    let mut visual = VisualTestContext::from_window(browser.handle.into(), cx);
    visual.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
}

fn woken_by_a_press(
    browser: &Browser,
    cx: &mut TestAppContext,
    at: gpui::Point<gpui::Pixels>,
) -> [Woken; 2] {
    browser.host.take_woken_pages();
    let mut visual = VisualTestContext::from_window(browser.handle.into(), cx);
    visual.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    let pressed = browser.host.take_woken_pages();
    visual.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    let released = browser.host.take_woken_pages();
    visual.run_until_parked();
    [pressed, released]
}

fn on_press_and_release(browser: &Browser, pages: Vec<TabId>) -> [Woken; 2] {
    let woken = vec![(browser.window.clone(), pages)];
    [woken.clone(), woken]
}

fn float_the_sidebar_in(browser: &Browser, cx: &mut TestAppContext) -> gpui::Bounds<gpui::Pixels> {
    let page = browser.bounds(cx, "page").expect("the page").center();
    let mut visual = VisualTestContext::from_window(browser.handle.into(), cx);
    visual.simulate_mouse_move(page, None, Modifiers::none());
    visual.simulate_mouse_move(gpui::point(gpui::px(1.), page.y), None, Modifiers::none());
    visual.run_until_parked();
    assert!(
        browser
            .state()
            .window(browser.window.as_str())
            .expect("the window")
            .chrome
            .sidebar_peeking,
        "moving to the edge floats the sidebar in"
    );
    browser
        .handle
        .update(cx, |view, window, cx| {
            view.peek.snap(1.0);
            window.refresh();
            cx.notify();
        })
        .expect("the browser window");
    browser.redraw(cx);
    browser
        .bounds(cx, "peek-sidebar")
        .expect("the floating sidebar")
}

#[gpui::test]
fn a_left_press_on_chrome_and_its_release_each_wake_the_shown_page(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let shown = browser.active();
    let at = empty_sidebar(&browser, cx);
    browser.host.take_woken_pages();
    let mut visual = VisualTestContext::from_window(browser.handle.into(), cx);
    visual.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    assert_eq!(
        browser.host.take_woken_pages(),
        vec![(browser.window.clone(), vec![shown.clone()])],
        "the press wakes the page before anything else happens"
    );
    let mut visual = VisualTestContext::from_window(browser.handle.into(), cx);
    visual.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(
        browser.host.take_woken_pages(),
        vec![(browser.window.clone(), vec![shown])],
        "the release wakes it again, for a row that switches on release"
    );
}

#[gpui::test]
fn a_left_press_on_the_page_itself_is_left_to_the_page(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let shown = browser.active();
    let raw = std::ptr::NonNull::<u16>::dangling().as_ptr() as usize;
    browser
        .host
        .set_native_views(shown.clone(), page_view(raw), None);
    browser.redraw(cx);
    let page = browser
        .bounds(cx, "page")
        .expect("the page is laid out")
        .center();
    assert!(
        cx.hit_test_native_view(browser.handle.into(), page)
            .is_some(),
        "the press lands on the page's own view"
    );
    let at = empty_sidebar(&browser, cx);
    browser.host.take_woken_pages();
    left_click(&browser, cx, page);
    assert_eq!(
        browser.host.take_woken_pages(),
        Vec::new(),
        "GPUI is told of a press on the page too, and leaves it to the page"
    );
    let mut visual = VisualTestContext::from_window(browser.handle.into(), cx);
    visual.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    assert_eq!(
        browser.host.take_woken_pages(),
        vec![(browser.window.clone(), vec![shown])],
        "a press on the sidebar beside it wakes it"
    );
    visual.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
}

#[gpui::test]
fn presses_with_other_buttons_leave_the_page_asleep(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let shown = browser.active();
    let at = empty_sidebar(&browser, cx);
    browser.host.take_woken_pages();
    for button in [MouseButton::Middle, MouseButton::Right] {
        let mut visual = VisualTestContext::from_window(browser.handle.into(), cx);
        visual.simulate_mouse_down(at, button, Modifiers::none());
        visual.simulate_mouse_up(at, button, Modifiers::none());
        visual.run_until_parked();
        browser.keys(cx, "escape");
    }
    assert_eq!(browser.host.take_woken_pages(), Vec::new());
    let mut visual = VisualTestContext::from_window(browser.handle.into(), cx);
    visual.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    assert_eq!(
        browser.host.take_woken_pages(),
        vec![(browser.window.clone(), vec![shown])],
        "a left press on the same spot does wake it"
    );
    visual.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
}

#[gpui::test]
fn a_row_press_wakes_the_page_it_leaves_before_it_switches(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let first = browser.active();
    let second = browser.new_tab(cx, "https://second.test/");
    browser.settle_rows(cx);
    assert_eq!(browser.active(), second);
    let row = tab_row(&browser, cx, &first).center();
    browser.host.take_woken_pages();
    browser.host.take_active_when_woken();
    let mut visual = VisualTestContext::from_window(browser.handle.into(), cx);
    visual.simulate_mouse_down(row, MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
    assert_eq!(
        browser.active(),
        first,
        "a plain row press switches on the press itself"
    );
    assert_eq!(
        browser.host.take_woken_pages(),
        vec![(browser.window.clone(), vec![second.clone()])],
        "the wake reaches the page shown when the press lands"
    );
    assert_eq!(
        browser.host.take_active_when_woken(),
        vec![Some(second)],
        "and goes out before the switch, while that page is still the active one"
    );
    let mut visual = VisualTestContext::from_window(browser.handle.into(), cx);
    visual.simulate_mouse_up(row, MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
    assert_eq!(
        browser.host.take_woken_pages(),
        vec![(browser.window.clone(), vec![first])]
    );
}

#[gpui::test]
fn while_a_cold_switch_holds_the_old_page_up_the_wake_names_the_old_page(cx: &mut TestAppContext) {
    crate::sidebar::motion_clock::step_by_hand();
    let browser = Browser::open(cx);
    let first = browser.new_tab(cx, "https://first.example/a");
    let second = browser.new_tab(cx, "https://second.example/b");
    browser
        .host
        .set_native_views(first.clone(), page_view(0x4100_0100), None);
    browser
        .host
        .set_native_views(second.clone(), page_view(0x4100_0200), None);
    browser.act(
        cx,
        Action::ActivateTab {
            tab: second.clone(),
        },
    );
    browser.redraw(cx);
    browser.act(cx, Action::ActivateTab { tab: first.clone() });
    browser.redraw(cx);
    let at = empty_sidebar(&browser, cx);
    browser.host.set_page_frame(
        second.clone(),
        Some(PageFrame {
            mark: 31,
            widget_hidden: true,
        }),
    );
    browser.act(
        cx,
        Action::ActivateTab {
            tab: second.clone(),
        },
    );
    browser.redraw(cx);
    assert_eq!(browser.active(), second);
    assert_eq!(
        woken_by_a_press(&browser, cx, at),
        on_press_and_release(&browser, vec![first.clone()]),
        "the old page is the one on screen until the new one draws"
    );
    browser.act(
        cx,
        Action::OpenPeek {
            window: browser.window.clone(),
            url: "https://peek.example".into(),
            source: None,
        },
    );
    browser.redraw(cx);
    assert!(browser.bounds(cx, "switch-hold-shield").is_some());
    assert!(browser.bounds(cx, "peek-overlay").is_some());
    let peek = browser
        .state()
        .shown_peek(browser.window.as_str())
        .expect("the peek is shown")
        .tab_id
        .clone();
    assert_eq!(
        woken_by_a_press(&browser, cx, at),
        on_press_and_release(&browser, vec![first, peek]),
        "a Peek opened while the hold is up is on screen too"
    );
    crate::sidebar::motion_clock::run_freely();
}

#[gpui::test]
fn the_wake_names_every_pane_of_a_split_and_only_a_full_screen_page(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let first = browser.active();
    let second = browser.new_tab(cx, "https://second.test/");
    browser.act(
        cx,
        Action::SplitTabs {
            tabs: vec![first.clone(), second.clone()],
            orientation: Orientation::Horizontal,
        },
    );
    let at = empty_sidebar(&browser, cx);
    assert_eq!(
        woken_by_a_press(&browser, cx, at),
        on_press_and_release(&browser, vec![first, second.clone()])
    );
    browser
        .host
        .set_native_views(second.clone(), page_view(0x4200_0200), None);
    browser.act(
        cx,
        Action::UpdatePage {
            tab: second.clone(),
            update: PageUpdate {
                fullscreen: Some(true),
                ..PageUpdate::default()
            },
        },
    );
    browser.redraw(cx);
    assert!(
        cx.hit_test_native_view(browser.handle.into(), at).is_some(),
        "the page in full screen covers where the sidebar was"
    );
    assert_eq!(
        woken_by_a_press(&browser, cx, at),
        [Vec::new(), Vec::new()],
        "a press there is the page's own"
    );
    let floating = float_the_sidebar_in(&browser, cx).center();
    assert!(
        cx.hit_test_native_view(browser.handle.into(), floating)
            .is_none(),
        "the floating sidebar is above the page"
    );
    assert_eq!(
        woken_by_a_press(&browser, cx, floating),
        on_press_and_release(&browser, vec![second]),
        "a page in full screen is the only one on screen"
    );
}

#[gpui::test]
fn a_peek_is_left_out_while_a_page_is_in_full_screen(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let outgoing = browser.active();
    let shown = browser.new_tab(cx, "https://shown.test/");
    browser.act(
        cx,
        Action::OpenPeek {
            window: browser.window.clone(),
            url: "https://peek.example".into(),
            source: None,
        },
    );
    let peek = browser
        .state()
        .shown_peek(browser.window.as_str())
        .expect("the peek is shown")
        .tab_id
        .clone();
    let named =
        |held: Option<&TabId>| displayed_page_ids_in(&browser.state(), &browser.window, held);
    assert_eq!(named(None), vec![shown.clone(), peek.clone()]);
    assert_eq!(named(Some(&outgoing)), vec![outgoing.clone(), peek]);
    browser
        .host
        .store()
        .dispatch(Action::UpdatePage {
            tab: shown.clone(),
            update: PageUpdate {
                fullscreen: Some(true),
                ..PageUpdate::default()
            },
        })
        .expect("the page goes full screen");
    assert!(
        browser
            .state()
            .shown_peek(browser.window.as_str())
            .is_some(),
        "the Peek stays open until the window's next frame"
    );
    assert_eq!(
        named(None),
        vec![shown],
        "the window draws no Peek over a page in full screen"
    );
    assert_eq!(named(Some(&outgoing)), vec![outgoing]);
    browser.redraw(cx);
    assert!(
        browser
            .state()
            .shown_peek(browser.window.as_str())
            .is_none(),
        "that frame closes the Peek"
    );
}

#[gpui::test]
fn an_open_peek_page_is_named_after_the_page_under_it(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let shown = browser.active();
    let at = empty_sidebar(&browser, cx);
    browser.act(
        cx,
        Action::OpenPeek {
            window: browser.window.clone(),
            url: "https://peek.example".into(),
            source: None,
        },
    );
    assert!(browser.bounds(cx, "peek-overlay").is_some());
    let peek = browser
        .state()
        .shown_peek(browser.window.as_str())
        .expect("the peek is shown")
        .tab_id
        .clone();
    assert_eq!(
        woken_by_a_press(&browser, cx, at),
        on_press_and_release(&browser, vec![shown, peek])
    );
}
