//! Global keyboard shortcut dispatch.

use rune::{GesturePhase, Key, KeyEvent, PointerButton, Tx, WheelEvent};

use crate::app::{Lyra, Page, Panel};
use crate::ui::lyrics_options;

fn is_miniplayer_shortcut(e: &KeyEvent) -> bool {
    if !e.mods.alt || e.mods.shift {
        return false;
    }
    e.is_command('m')
        || ((e.mods.ctrl || e.mods.cmd)
            && matches!(&e.key, Key::Text(t) if t.eq_ignore_ascii_case("m")))
}

/// Capture-phase shortcut handler so Space always toggles play/pause outside text inputs,
/// even when a button, track row or scroll container currently holds keyboard focus.
pub fn on_key_capture(s: &mut Lyra, e: &KeyEvent, tx: &mut Tx) -> bool {
    if tx.text_focused() || e.mods.ctrl || e.mods.cmd || e.mods.alt || e.mods.shift {
        return false;
    }
    // In the font menu, Space picks the font.
    if s.font_menu.is_some_and(|menu| menu.is_shown(s)) {
        return false;
    }
    if matches!(&e.key, Key::Text(t) if t == " ") {
        if !tx.key_repeat() {
            s.toggle_play();
        }
        return true;
    }
    false
}

pub fn on_key(s: &mut Lyra, e: &KeyEvent, tx: &mut Tx) -> bool {
    if is_miniplayer_shortcut(e) {
        s.toggle_miniplayer(tx);
        return true;
    }
    if e.is_command('f') {
        if s.mini.active {
            s.set_miniplayer(false, tx);
        }
        s.go(Page::Search);
        tx.focus("search-input", true);
        return true;
    }
    if e.is_command('l') {
        s.go_to_current(tx);
        return true;
    }
    if e.is_command('n') {
        if s.new_playlist.is_none() {
            let tracks = s
                .add_playlist
                .as_ref()
                .map(|menu| menu.tracks.clone())
                .unwrap_or_default();
            s.open_new_playlist(tracks);
            tx.focus("new-playlist-name", true);
        }
        return true;
    }
    if tx.text_focused() {
        if e.key == Key::Escape {
            if let Some(ed) = &mut s.smart_playlist_editor
                && ed.open_picker.is_some()
            {
                ed.open_picker = None;
                return true;
            }
            if s.search_focused && s.suggestions_visible() {
                s.dismiss_suggestions();
                return true;
            }
            s.search_focused = false;
            s.suggestion_cursor = None;
            s.sort_menu = None;
            s.playlist_sort_open = false;
        }
        return false;
    }
    let ctrl = e.mods.cmd || e.mods.ctrl;
    // Keys the open font menu has no use for must not control what is behind it.
    if e.key != Key::Escape && !ctrl && s.font_menu.is_some_and(|menu| menu.is_shown(s)) {
        return true;
    }
    match &e.key {
        Key::Text(t) if t == " " => s.toggle_play(),
        Key::Text(t) if t == "/" && !s.mini.active && !s.has_open_modal() => {
            s.go(Page::Search);
            tx.focus("search-input", true);
        }
        Key::Text(t)
            if t.eq_ignore_ascii_case("f")
                && !ctrl
                && !e.mods.alt
                && !s.mini.active
                && !s.has_open_modal() =>
        {
            if !s.toggle_fullscreen() {
                return false;
            }
        }
        Key::Text(t)
            if t.eq_ignore_ascii_case("l")
                && e.mods.shift
                && !ctrl
                && !e.mods.alt
                && !s.has_open_modal() =>
        {
            s.toggle_lyrics_overlay();
        }
        Key::Text(t)
            if t.eq_ignore_ascii_case("l") && !ctrl && !e.mods.alt && !s.has_open_modal() =>
        {
            s.toggle_lyrics(tx);
        }
        Key::Text(t) if t.eq_ignore_ascii_case("m") && !ctrl && !e.mods.alt => {
            if !tx.key_repeat() {
                s.toggle_mute();
            }
        }
        Key::Left if ctrl => s.prev(),
        Key::Right if ctrl => s.next(),
        Key::Left => s.seek_by(-10_000.0),
        Key::Right => s.seek_by(10_000.0),
        Key::Up if !ctrl => s.nudge_volume(0.05),
        Key::Down if !ctrl => s.nudge_volume(-0.05),
        Key::Escape if s.sort_menu.is_some() => s.sort_menu = None,
        Key::Escape if s.playlist_sort_open => s.playlist_sort_open = false,
        Key::Escape if s.search_focused => {
            s.search_focused = false;
            s.suggestions_dismissed = true;
            s.suggestion_cursor = None;
        }
        Key::Escape if s.smart_playlist_editor.is_some() => {
            if let Some(ed) = &mut s.smart_playlist_editor
                && ed.open_picker.is_some()
            {
                ed.open_picker = None;
            } else {
                s.close_smart_playlist_editor();
            }
        }
        Key::Escape if s.duplicates.is_some() => s.close_duplicates(),
        Key::Escape if s.info_sheet.is_some() => s.close_track_info(),
        Key::Escape if s.eq_preset_menu_open => s.eq_preset_menu_open = false,
        Key::Escape if s.eq_open => s.close_equalizer(),
        Key::Escape if s.output_picker_open => s.close_output_picker(),
        Key::Escape if s.font_menu.is_some_and(|m| m.is_shown(s)) => s.font_menu = None,
        Key::Escape if lyrics_options::is_shown(s) => s.lyrics_options_open = false,
        Key::Escape if s.quality_popover_open => s.close_quality_popover(),
        Key::Escape if s.mini.active && s.mini.panel != Panel::None => {
            s.toggle_mini_panel(Panel::None, tx);
        }
        Key::Escape => {
            // Now Playing closes its lyrics or queue panel before the screen itself.
            if !s.escape_key() {
                return false;
            }
        }
        _ => return false,
    }
    true
}

/// Opening horizontal travel (pt) before locking into a back/forward trackpad swipe.
const SWIPE_DEADZONE_PX: f32 = 18.0;
/// Opening vertical travel (pt) before locking into normal vertical scroll.
const SWIPE_VERTICAL_LOCK_PX: f32 = 10.0;
/// Required horizontal dominance (`|dx| >= ratio * |dy|`) to recognise a navigation swipe.
const SWIPE_HORIZONTAL_RATIO: f32 = 1.8;
/// Horizontal travel (pt) that commits navigation immediately mid-gesture.
const SWIPE_COMMIT_PX: f32 = 64.0;
/// Minimum horizontal travel (pt) to commit navigation on finger lift (`GesturePhase::Ended`).
const SWIPE_RELEASE_COMMIT_PX: f32 = 34.0;
/// Idle gap (seconds) after which an unphased `Moved` delta starts a fresh gesture.
const SWIPE_IDLE_RESET_SECS: f64 = 0.25;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum NavSwipePhase {
    #[default]
    Idle,
    /// Accumulating opening trackpad deltas before locking horizontal swipe vs vertical scroll.
    Probing,
    /// Gesture belongs to scrolling (or navigation in that direction is unavailable).
    LockedScroll,
    /// Actively tracking a horizontal back (`back = true`) or forward (`back = false`) swipe.
    Swiping { back: bool },
    /// Navigation already fired for this gesture; absorb trailing deltas until fingers lift.
    Committed,
}

/// Two-finger trackpad horizontal swipe navigation state (`on_nav_wheel`).
#[derive(Debug, Default)]
pub struct NavSwipe {
    phase: NavSwipePhase,
    accum_dx: f32,
    accum_dy: f32,
    last_time: Option<f64>,
    /// Absorb inertial momentum events right after a committed swipe so coast never scrolls
    /// shelves on the newly navigated page.
    swallow_momentum: bool,
}

impl NavSwipe {
    fn begin_probe(&mut self) {
        self.phase = NavSwipePhase::Probing;
        self.accum_dx = 0.0;
        self.accum_dy = 0.0;
        self.swallow_momentum = false;
    }

    fn reset_idle(&mut self, swallow_momentum: bool) {
        self.phase = NavSwipePhase::Idle;
        self.accum_dx = 0.0;
        self.accum_dy = 0.0;
        self.swallow_momentum = swallow_momentum;
    }
}

/// Trackpad two-finger horizontal swipe navigation (`go_back` / `go_forward`) on the main
/// content viewport.
///
/// In Rune's wheel coordinate convention (natural scroll: positive `dx` moves content right /
/// scrolls left), swiping toward the previous page (`dx > 0`) navigates back and swiping toward
/// the next page (`dx < 0`) navigates forward. Horizontal shelves (`kit::horizontal_strip`) sit
/// beneath this handler and claim horizontal swipes first whenever they still have room to scroll.
pub fn on_nav_wheel(s: &mut Lyra, ev: WheelEvent, tx: &mut Tx) -> bool {
    if ev.touch
        || !ev.precise
        || ev.notch
        || ev.mods.ctrl
        || ev.mods.alt
        || ev.mods.cmd
        || ev.mods.shift
    {
        return false;
    }
    if s.has_open_modal() {
        s.nav_swipe.reset_idle(false);
        return false;
    }
    if ev.momentum {
        if s.nav_swipe.swallow_momentum
            || matches!(
                s.nav_swipe.phase,
                NavSwipePhase::Swiping { .. } | NavSwipePhase::Committed
            )
        {
            if ev.phase == GesturePhase::Ended {
                s.nav_swipe.reset_idle(false);
            }
            tx.live_only();
            return true;
        }
        return false;
    }

    let ended = ev.phase == GesturePhase::Ended;
    if ev.phase == GesturePhase::Began {
        s.nav_swipe.begin_probe();
    } else if s.nav_swipe.phase == NavSwipePhase::Idle
        || (s.nav_swipe.phase != NavSwipePhase::Committed
            && ev.time.zip(s.nav_swipe.last_time).is_some_and(|(now, prev)| {
                now >= prev && (now - prev) > SWIPE_IDLE_RESET_SECS
            }))
    {
        s.nav_swipe.begin_probe();
    }
    if let Some(t) = ev.time {
        s.nav_swipe.last_time = Some(t);
    }

    match s.nav_swipe.phase {
        NavSwipePhase::Idle => false,
        NavSwipePhase::LockedScroll => {
            if ended {
                s.nav_swipe.reset_idle(false);
            }
            false
        }
        NavSwipePhase::Committed => {
            if ended {
                s.nav_swipe.reset_idle(true);
            }
            tx.live_only();
            true
        }
        NavSwipePhase::Probing => {
            if ev.dx == 0.0 && ev.dy == 0.0 {
                if ended {
                    s.nav_swipe.reset_idle(false);
                }
                return false;
            }
            s.nav_swipe.accum_dx += ev.dx;
            s.nav_swipe.accum_dy += ev.dy;
            let dx = s.nav_swipe.accum_dx;
            let dy = s.nav_swipe.accum_dy;
            let abs_dx = dx.abs();
            let abs_dy = dy.abs();

            if abs_dy >= SWIPE_VERTICAL_LOCK_PX && abs_dx < SWIPE_HORIZONTAL_RATIO * abs_dy {
                s.nav_swipe.phase = if ended {
                    NavSwipePhase::Idle
                } else {
                    NavSwipePhase::LockedScroll
                };
                tx.release_wheel_owner();
                return false;
            }

            if abs_dx >= SWIPE_DEADZONE_PX && abs_dx >= SWIPE_HORIZONTAL_RATIO * abs_dy {
                let back = dx > 0.0;
                let can_nav = if back {
                    !s.back.is_empty()
                } else {
                    !s.fwd.is_empty()
                };
                if !can_nav {
                    s.nav_swipe.phase = if ended {
                        NavSwipePhase::Idle
                    } else {
                        NavSwipePhase::LockedScroll
                    };
                    tx.release_wheel_owner();
                    return false;
                }
                s.nav_swipe.phase = NavSwipePhase::Swiping { back };
                let travel = if back { dx } else { -dx };
                if !ev.cancelled
                    && (travel >= SWIPE_COMMIT_PX || (ended && travel >= SWIPE_RELEASE_COMMIT_PX))
                {
                    if back {
                        s.go_back();
                    } else {
                        s.go_forward();
                    }
                    if ended {
                        s.nav_swipe.reset_idle(true);
                    } else {
                        s.nav_swipe.phase = NavSwipePhase::Committed;
                    }
                    return true;
                }
                if ended {
                    s.nav_swipe.reset_idle(false);
                }
                tx.live_only();
                return true;
            }

            if ended {
                s.nav_swipe.reset_idle(false);
                return false;
            }

            // Hold handler ownership only for clearly horizontal opening deltas in a navigable
            // direction so vertical scrolling still starts on frame 1 with zero delay.
            let back = dx > 0.0;
            let can_nav = if back {
                !s.back.is_empty()
            } else {
                !s.fwd.is_empty()
            };
            if dx != 0.0 && abs_dx >= abs_dy && can_nav {
                tx.live_only();
                true
            } else {
                false
            }
        }
        NavSwipePhase::Swiping { back } => {
            s.nav_swipe.accum_dx += ev.dx;
            s.nav_swipe.accum_dy += ev.dy;
            if ev.cancelled {
                s.nav_swipe.reset_idle(false);
                tx.live_only();
                return true;
            }
            let travel = if back {
                s.nav_swipe.accum_dx
            } else {
                -s.nav_swipe.accum_dx
            };
            if travel >= SWIPE_COMMIT_PX || (ended && travel >= SWIPE_RELEASE_COMMIT_PX) {
                if back {
                    s.go_back();
                } else {
                    s.go_forward();
                }
                if ended {
                    s.nav_swipe.reset_idle(true);
                } else {
                    s.nav_swipe.phase = NavSwipePhase::Committed;
                }
                return true;
            }
            if ended {
                s.nav_swipe.reset_idle(false);
            }
            tx.live_only();
            true
        }
    }
}

pub fn on_button(s: &mut Lyra, button: PointerButton) -> bool {
    if s.has_open_modal() {
        return false;
    }
    match button {
        PointerButton::Back if !s.back.is_empty() => s.go_back(),
        PointerButton::Forward if !s.fwd.is_empty() => s.go_forward(),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use rune::{Env, Key, KeyEvent, Mods, PointerButton, Runtime};

    use super::{is_miniplayer_shortcut, on_button, on_key, on_key_capture};
    use crate::app::{Lyra, Panel, Saved};
    use crate::backend::Backend;
    use lyra_core::PlayerState;

    fn text_key(ch: &str) -> KeyEvent {
        KeyEvent {
            key: Key::Text(ch.into()),
            mods: Mods::default(),
        }
    }

    fn runtime_with_track() -> Runtime<Lyra> {
        let mut s = Lyra::new(Backend::mock(), Saved::default());
        s.sync = true;
        s.now = Some(lyra_core::Track {
            id: "t1".into(),
            title: "Test Track".into(),
            artist: "Test Artist".into(),
            album: "Test Album".into(),
            ..Default::default()
        });
        let mut rt = Runtime::new(s, crate::ui::view, (1440.0, 900.0), Env::default());
        rt.on_key = Some(on_key);
        rt.frame(0.0);
        rt
    }

    #[test]
    fn miniplayer_shortcut_matches_ctrl_alt_m_and_opt_cmd_m() {
        let ctrl_alt_m = KeyEvent {
            key: Key::Command('m'),
            mods: Mods {
                ctrl: true,
                cmd: true,
                alt: true,
                ..Mods::default()
            },
        };
        assert!(is_miniplayer_shortcut(&ctrl_alt_m));

        let text_fallback = KeyEvent {
            key: Key::Text("m".into()),
            mods: Mods {
                ctrl: true,
                alt: true,
                ..Mods::default()
            },
        };
        assert!(is_miniplayer_shortcut(&text_fallback));

        let plain_cmd_m = KeyEvent {
            key: Key::Command('m'),
            mods: Mods {
                ctrl: true,
                cmd: true,
                ..Mods::default()
            },
        };
        assert!(!is_miniplayer_shortcut(&plain_cmd_m));
    }

    #[test]
    fn back_and_forward_buttons_follow_navigation_history() {
        let mut app = crate::app::Lyra::new(Backend::mock(), Saved::default());
        app.go(crate::app::Page::Browse);
        app.go(crate::app::Page::Radio);

        assert!(on_button(&mut app, PointerButton::Back));
        assert_eq!(app.page, crate::app::Page::Browse);
        assert!(on_button(&mut app, PointerButton::Forward));
        assert_eq!(app.page, crate::app::Page::Radio);
    }

    #[test]
    fn unavailable_back_and_forward_buttons_are_not_consumed() {
        let mut app = crate::app::Lyra::new(Backend::mock(), Saved::default());

        assert!(!on_button(&mut app, PointerButton::Back));
        assert!(!on_button(&mut app, PointerButton::Forward));
    }

    #[test]
    fn f_toggles_now_playing_fullscreen_when_playing() {
        let mut rt = runtime_with_track();
        assert!(!rt.state.fullscreen);

        rt.key(text_key("f"));
        rt.frame(0.1);
        assert!(rt.state.fullscreen);

        rt.key(text_key("F"));
        rt.frame(0.2);
        assert!(!rt.state.fullscreen);

        // Ignored when nothing is playing.
        rt.state.now = None;
        rt.key(text_key("f"));
        rt.frame(0.3);
        assert!(!rt.state.fullscreen);
    }

    #[test]
    fn l_toggles_lyrics_in_drawer_fullscreen_and_miniplayer() {
        let mut rt = runtime_with_track();
        assert_eq!(rt.state.panel, Panel::None);

        // Normal window drawer
        rt.state.sidebar_overlay = true;
        rt.key(text_key("l"));
        rt.frame(0.1);
        assert_eq!(rt.state.panel, Panel::Lyrics);
        assert!(!rt.state.sidebar_overlay);

        rt.key(text_key("L"));
        rt.frame(0.2);
        assert_eq!(rt.state.panel, Panel::None);

        // Fullscreen Now Playing
        rt.key(text_key("f"));
        rt.frame(0.3);
        assert!(rt.state.fullscreen);
        assert_eq!(rt.state.fs_panel, Panel::Lyrics);

        rt.key(text_key("l"));
        rt.frame(0.4);
        assert_eq!(rt.state.fs_panel, Panel::None);

        rt.key(text_key("l"));
        rt.frame(0.5);
        assert_eq!(rt.state.fs_panel, Panel::Lyrics);

        // MiniPlayer
        rt.state.fullscreen = false;
        rt.state.mini.active = true;
        rt.state.mini.panel = Panel::None;
        rt.key(text_key("l"));
        rt.frame(0.6);
        assert_eq!(rt.state.mini.panel, Panel::Lyrics);

        rt.key(text_key("l"));
        rt.frame(0.7);
        assert_eq!(rt.state.mini.panel, Panel::None);

        // F does not open fullscreen while MiniPlayer is active.
        rt.key(text_key("f"));
        rt.frame(0.8);
        assert!(!rt.state.fullscreen);
    }

    #[test]
    fn f_and_l_do_not_trigger_while_typing_in_search() {
        let mut rt = runtime_with_track();
        rt.key(text_key("/"));
        rt.frame(0.1);

        rt.key(text_key("f"));
        rt.key(text_key("l"));
        rt.frame(0.2);

        assert!(!rt.state.fullscreen);
        assert_eq!(rt.state.panel, Panel::None);
    }

    #[test]
    fn space_toggles_play_pause_outside_text_inputs() {
        let mut rt = runtime_with_track();
        rt.state.status.state = PlayerState::Playing;

        // Capture-phase handler toggles play/pause even when a non-text element is focused.
        let mut tx = rune::Tx::default();
        assert!(on_key_capture(&mut rt.state, &text_key(" "), &mut tx));
        assert_eq!(rt.state.status.state, PlayerState::Paused);

        // Fallback on_key handler also toggles play/pause.
        rt.key(text_key(" "));
        rt.frame(0.2);
        assert_eq!(rt.state.status.state, PlayerState::Playing);

        // Ignored while typing in search.
        rt.key(text_key("/"));
        rt.frame(0.3);
        rt.key(text_key(" "));
        rt.frame(0.4);
        assert_eq!(rt.state.status.state, PlayerState::Playing);
    }

    #[test]
    fn shortcuts_and_mouse_navigation_blocked_behind_open_modals_and_miniplayer_closes_modals() {
        let mut app = crate::app::Lyra::new(Backend::mock(), Saved::default());
        app.sync = true;
        app.now = Some(lyra_core::Track {
            id: "t1".into(),
            title: "Song".into(),
            ..Default::default()
        });
        app.go(crate::app::Page::Browse);
        app.go(crate::app::Page::Radio);
        app.open_equalizer();
        assert!(app.has_open_modal());

        let mut tx = rune::Tx::default();
        assert!(!on_key(&mut app, &text_key("/"), &mut tx));
        assert_eq!(app.page, crate::app::Page::Radio);
        assert!(!on_key(&mut app, &text_key("f"), &mut tx));
        assert!(!app.fullscreen);
        assert!(!on_key(&mut app, &text_key("l"), &mut tx));
        assert_eq!(app.panel, Panel::None);
        assert!(!on_button(&mut app, PointerButton::Back));
        assert_eq!(app.page, crate::app::Page::Radio);

        // Entering MiniPlayer closes open modal sheets.
        app.open_new_smart_playlist_editor();
        app.open_new_playlist(Vec::new());
        app.set_miniplayer(true, &mut tx);
        assert!(app.mini.active);
        assert!(!app.has_open_modal());
        assert!(!app.eq_open);
        assert!(app.smart_playlist_editor.is_none());
        assert!(app.new_playlist.is_none());
    }

    #[test]
    fn trackpad_two_finger_swipe_navigates_back_and_forward_and_ignores_noise() {
        use rune::{GesturePhase, WheelEvent};

        let mut app = crate::app::Lyra::new(Backend::mock(), Saved::default());
        app.sync = true;
        app.boot();
        app.go(crate::app::Page::Browse);
        app.go(crate::app::Page::Radio);

        let mut rt = Runtime::new(app, crate::ui::view, (1440.0, 900.0), Env::default());
        rt.set_trackpad_momentum(true);
        rt.frame(0.0);
        rt.frame(0.1);

        let swipe_ev = |dx: f32, dy: f32, phase: GesturePhase| {
            WheelEvent::new(dx, dy)
                .at(900.0, 110.0)
                .phase(phase)
                .precise(true)
        };

        // Notched mouse wheel horizontal deltas must not navigate.
        rt.wheel_event(
            WheelEvent::new(120.0, 0.0)
                .at(900.0, 110.0)
                .notch(true)
                .precise(false),
        );
        rt.frame(0.05);
        assert_eq!(rt.state.page, crate::app::Page::Radio);

        // Vertical scroll with slight horizontal wobble must not navigate.
        rt.wheel_event(swipe_ev(0.0, 0.0, GesturePhase::Began));
        rt.wheel_event(swipe_ev(12.0, -40.0, GesturePhase::Moved));
        rt.wheel_event(swipe_ev(10.0, -40.0, GesturePhase::Moved));
        rt.wheel_event(swipe_ev(0.0, 0.0, GesturePhase::Ended));
        rt.frame(0.05);
        assert_eq!(rt.state.page, crate::app::Page::Radio);

        // Two-finger swipe back (dx > 0 = natural scroll left) navigates once and ignores
        // trailing deltas + inertial momentum of the same gesture.
        rt.wheel_event(swipe_ev(0.0, 0.0, GesturePhase::Began));
        rt.wheel_event(swipe_ev(24.0, 0.0, GesturePhase::Moved));
        rt.frame(0.016);
        assert_eq!(rt.state.page, crate::app::Page::Radio);
        rt.wheel_event(swipe_ev(48.0, 0.0, GesturePhase::Moved));
        rt.frame(0.016);
        assert_eq!(rt.state.page, crate::app::Page::Browse);
        // Trailing motion and momentum must not pop all the way back to Home.
        rt.wheel_event(swipe_ev(80.0, 0.0, GesturePhase::Moved));
        rt.wheel_event(swipe_ev(0.0, 0.0, GesturePhase::Ended));
        rt.wheel_event(swipe_ev(90.0, 0.0, GesturePhase::Moved).momentum(true));
        rt.frame(0.016);
        assert_eq!(rt.state.page, crate::app::Page::Browse);

        // Two-finger swipe forward (dx < 0) navigates forward to Radio.
        rt.wheel_event(swipe_ev(0.0, 0.0, GesturePhase::Began));
        rt.wheel_event(swipe_ev(-26.0, 0.0, GesturePhase::Moved));
        rt.wheel_event(swipe_ev(-44.0, 0.0, GesturePhase::Moved));
        rt.wheel_event(swipe_ev(0.0, 0.0, GesturePhase::Ended));
        rt.frame(0.016);
        assert_eq!(rt.state.page, crate::app::Page::Radio);

        // Short quick flick committed on finger lift (34..64 pt) navigates back.
        rt.wheel_event(swipe_ev(0.0, 0.0, GesturePhase::Began));
        rt.wheel_event(swipe_ev(40.0, 0.0, GesturePhase::Moved));
        rt.frame(0.016);
        assert_eq!(rt.state.page, crate::app::Page::Radio);
        rt.wheel_event(swipe_ev(0.0, 0.0, GesturePhase::Ended));
        rt.frame(0.016);
        assert_eq!(rt.state.page, crate::app::Page::Browse);

        // Cancelled swipe must not navigate.
        rt.wheel_event(swipe_ev(0.0, 0.0, GesturePhase::Began));
        rt.wheel_event(swipe_ev(40.0, 0.0, GesturePhase::Moved));
        rt.wheel_event(swipe_ev(0.0, 0.0, GesturePhase::Ended).cancelled(true));
        rt.frame(0.016);
        assert_eq!(rt.state.page, crate::app::Page::Browse);
    }

    #[test]
    fn horizontal_shelf_consumes_swipe_until_left_edge_then_bubbles_back_navigation() {
        use rune::{GesturePhase, WheelEvent};

        let mut app = crate::app::Lyra::new(Backend::mock(), Saved::default());
        app.sync = true;
        app.boot();
        app.go(crate::app::Page::Browse);

        let mut rt = Runtime::new(app, crate::ui::view, (900.0, 900.0), Env::default());
        rt.frame(0.0);
        rt.frame(0.1);

        let strip_rect = rt
            .presented("genre-scroll")
            .expect("browse genre-scroll strip")
            .0;
        let cx = strip_rect[0] + strip_rect[2] * 0.5;
        let cy = strip_rect[1] + strip_rect[3] * 0.5;

        // Scroll the horizontal genre strip to the right first (dx < 0 increases offset_x).
        rt.wheel_event(
            WheelEvent::new(0.0, 0.0)
                .at(cx, cy)
                .phase(GesturePhase::Began)
                .precise(true),
        );
        rt.wheel_event(
            WheelEvent::new(-120.0, 0.0)
                .at(cx, cy)
                .phase(GesturePhase::Moved)
                .precise(true),
        );
        rt.wheel_event(
            WheelEvent::new(0.0, 0.0)
                .at(cx, cy)
                .phase(GesturePhase::Ended)
                .precise(true),
        );
        rt.frame(0.05);
        assert_eq!(rt.state.page, crate::app::Page::Browse);
        let (off_after_right, max_x) = rt.state.hscroll_bounds_for("browse-genres").get();
        assert!(max_x > 10.0, "expected overflowing genre strip, max_x={max_x}");
        assert!(
            off_after_right > 10.0,
            "shelf should have scrolled right, offset_x={off_after_right}"
        );

        // Swiping back (dx > 0) while the shelf is scrolled must scroll the shelf back to 0,
        // NOT navigate away from Browse.
        rt.wheel_event(
            WheelEvent::new(0.0, 0.0)
                .at(cx, cy)
                .phase(GesturePhase::Began)
                .precise(true),
        );
        rt.wheel_event(
            WheelEvent::new(140.0, 0.0)
                .at(cx, cy)
                .phase(GesturePhase::Moved)
                .precise(true),
        );
        rt.wheel_event(
            WheelEvent::new(0.0, 0.0)
                .at(cx, cy)
                .phase(GesturePhase::Ended)
                .precise(true),
        );
        rt.frame(0.05);
        assert_eq!(
            rt.state.page,
            crate::app::Page::Browse,
            "shelf with remaining left scroll must consume swipe instead of navigating back"
        );
        // Settle any rubber-band return to offset_x == 0.
        for _ in 0..30 {
            rt.frame(0.02);
        }
        let (off_at_edge, _) = rt.state.hscroll_bounds_for("browse-genres").get();
        assert!(off_at_edge <= 0.5, "expected shelf back at left edge, got {off_at_edge}");

        // Now at the left edge of the shelf, a fresh back swipe navigates back to Home.
        rt.wheel_event(
            WheelEvent::new(0.0, 0.0)
                .at(cx, cy)
                .phase(GesturePhase::Began)
                .precise(true),
        );
        rt.wheel_event(
            WheelEvent::new(30.0, 0.0)
                .at(cx, cy)
                .phase(GesturePhase::Moved)
                .precise(true),
        );
        rt.wheel_event(
            WheelEvent::new(50.0, 0.0)
                .at(cx, cy)
                .phase(GesturePhase::Moved)
                .precise(true),
        );
        rt.wheel_event(
            WheelEvent::new(0.0, 0.0)
                .at(cx, cy)
                .phase(GesturePhase::Ended)
                .precise(true),
        );
        rt.frame(0.05);
        assert_eq!(rt.state.page, crate::app::Page::Home);
    }
}
