//! What the tests of the rows and the pages drive them with: a `Ui` with no
//! window and no GPU over a store of the test's, the pointer, the keys, the
//! wheel and the clock, and what to look for in what it paints.

use crate::ipc::{Applied, Failed, READS, Reply, applied_of};
use crate::state::{AppState, Options, Page};
use crate::store::Store;
use crate::theme::*;
use anti_webui::core::Ui;
use anti_webui::core::event::{Key, KeyEvent, Modifiers, NamedKey, PointerButton, WindowEvent};
use anti_webui::core::geometry::{PointF, RectI, Scale, SizeI};
use anti_webui::core::platform::{PlatformRequest, PopupParams};
use anti_webui::core::scene::{GlyphRun, Primitive, Quad, Scene};
use anti_webui::prelude::*;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How wide a row is on a page of the window at its first size: 780, less
/// the column of 172 (frame.rs, `SIDEBAR_W`) and the page's margins of 16
/// (pages.rs, `MARGIN`).
pub(crate) const W: f32 = 576.0;

/// How wide a page is in the window at its first size: 780 less the column
/// of 172.
pub(crate) const PAGE_W: i32 = 608;

/// Rows on a `Ui` with no window and no GPU, at scale 1, one under the
/// other from the top left, over the settings in `store`. Every change that
/// was made is kept in `written`.
pub(crate) struct Open {
    pub(crate) ui: Ui,
    pub(crate) state: AppState,
    pub(crate) written: Rc<RefCell<Vec<Value>>>,
}

impl Open {
    pub(crate) fn new(store: Store, rows: impl FnOnce(AppState) -> Vec<Div> + 'static) -> Open {
        Open::rooted(store, move |state| {
            div()
                .w(W)
                .flex()
                .flex_col()
                .gap(8.0_f32)
                .children(rows(state))
        })
    }

    /// What `content` builds, in the window's colours and text, in a
    /// window of 800 by 600.
    pub(crate) fn rooted(store: Store, content: impl FnOnce(AppState) -> Div + 'static) -> Open {
        Open::sized(store, SizeI::new(800, 600), content)
    }

    /// A page as `build` makes it, in a window as wide as the frame's pages
    /// and `height` high: its rows are then [`W`] wide, 16 from its left.
    pub(crate) fn page(
        store: Store,
        height: i32,
        build: impl FnOnce(AppState) -> Div + 'static,
    ) -> Open {
        Open::sized(store, SizeI::new(PAGE_W, height), move |state| {
            div().size_full().flex().flex_col().child(build(state))
        })
    }

    /// What `content` builds, in the window's colours and text, in a
    /// window of `size`.
    pub(crate) fn sized(
        store: Store,
        size: SizeI,
        content: impl FnOnce(AppState) -> Div + 'static,
    ) -> Open {
        let made: Rc<Cell<Option<AppState>>> = Rc::default();
        let out = made.clone();
        let mut ui = Ui::new(move || {
            install();
            let state = AppState::new(Page::default(), store, &Options::default());
            out.set(Some(state));
            div()
                .size_full()
                .bg(color(GROUND))
                .text_color(color(TEXT))
                .font_family(FONT_FAMILY)
                .text_size(FONT_SIZE)
                .line_height(LineHeight::Normal)
                .child(content(state))
        });
        first_frame(&mut ui, size, Scale::ONE);
        let state = made.get().expect("the root ran");
        let written: Rc<RefCell<Vec<Value>>> = Rc::default();
        let kept = written.clone();
        state.on_saved(move |settings| kept.borrow_mut().push(settings.clone()));
        Open { ui, state, written }
    }

    /// The whole window, as the frame builds it (`frame::root`), with
    /// `options`, `height` logical pixels high at `scale`: the countdown's
    /// dialog, the snackbars and the close hook are there. The pages are in
    /// the window's first width, 780.
    pub(crate) fn window(store: Store, options: Options, scale: f64, height: i32) -> Open {
        let made: Rc<Cell<Option<AppState>>> = Rc::default();
        let out = made.clone();
        let mut ui = Ui::new(move || {
            install();
            let state = AppState::new(Page::default(), store, &options);
            out.set(Some(state));
            crate::frame::root(state)
        });
        let scale = Scale::from_f64(scale);
        let size = SizeI::new(
            scale.px(crate::frame::WIDTH as f32),
            scale.px(height as f32),
        );
        first_frame(&mut ui, size, scale);
        let state = made.get().expect("the root ran");
        let written: Rc<RefCell<Vec<Value>>> = Rc::default();
        let kept = written.clone();
        state.on_saved(move |settings| kept.borrow_mut().push(settings.clone()));
        Open { ui, state, written }
    }

    /// One row.
    pub(crate) fn row(store: Store, row: impl FnOnce(AppState) -> Div + 'static) -> Open {
        Open::new(store, move |state| vec![row(state)])
    }

    pub(crate) fn writes(&self) -> usize {
        self.written.borrow().len()
    }

    pub(crate) fn stored(&self, path: &str) -> Option<Value> {
        self.state.read(|store| store.get(path).cloned())
    }

    pub(crate) fn move_to(&mut self, x: f32, y: f32) {
        self.ui.handle_event(WindowEvent::PointerMoved {
            position: PointF::new(x, y),
            modifiers: Modifiers::default(),
        });
        self.ui.update();
    }

    pub(crate) fn button(&mut self, x: f32, y: f32, pressed: bool) {
        self.ui.handle_event(WindowEvent::PointerButton {
            position: PointF::new(x, y),
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::default(),
            time: 0,
        });
        self.ui.update();
    }

    pub(crate) fn click(&mut self, x: f32, y: f32) {
        self.move_to(x, y);
        self.button(x, y, true);
        self.button(x, y, false);
    }

    pub(crate) fn key(&mut self, key: NamedKey) {
        for pressed in [true, false] {
            self.ui.handle_event(WindowEvent::Key(KeyEvent {
                key: Key::Named(key),
                text: None,
                modifiers: Modifiers::default(),
                pressed,
                repeat: false,
            }));
        }
        self.ui.update();
    }

    /// A turn of the wheel at (x, y): `up` away from the user.
    pub(crate) fn wheel(&mut self, x: f32, y: f32, up: bool) {
        // A notch: a wheel turned away scrolls up, which is less.
        self.wheel_by(x, y, 0.0, if up { -1.0 } else { 1.0 });
    }

    /// A wheel event at (x, y) that moves this much across and down.
    pub(crate) fn wheel_by(&mut self, x: f32, y: f32, across: f32, down: f32) {
        self.scroll(
            x,
            y,
            (across, down),
            ScrollSource::Wheel,
            ScrollPhase::Single,
            0,
        );
    }

    pub(crate) fn scroll(
        &mut self,
        x: f32,
        y: f32,
        (delta_x, delta_y): (f32, f32),
        source: ScrollSource,
        phase: ScrollPhase,
        time: u32,
    ) {
        self.ui.handle_event(WindowEvent::Scroll {
            position: PointF::new(x, y),
            delta_x,
            delta_y,
            modifiers: Modifiers::default(),
            source,
            phase,
            time,
        });
        self.ui.update();
    }

    /// Fingers on a touchpad at (x, y) moving `down` every 10 ms, then
    /// leaving with speed left, as anti-webui-core's tests/kinetic.rs
    /// flicks: the toolkit makes the inertia.
    pub(crate) fn flick(&mut self, x: f32, y: f32, down: f32) {
        for (down, phase, time) in [
            (down, ScrollPhase::Began, 1000),
            (down, ScrollPhase::Moved, 1010),
            (down, ScrollPhase::Moved, 1020),
            (0.0, ScrollPhase::Lifted { fling: true }, 1025),
        ] {
            self.scroll(x, y, (0.0, down), ScrollSource::Touchpad, phase, time);
        }
    }

    /// Runs the timers that are due `ms` from now.
    pub(crate) fn after(&mut self, ms: u64) {
        self.at(Instant::now() + Duration::from_millis(ms));
    }

    /// Runs the timers that are due at `now`.
    pub(crate) fn at(&mut self, now: Instant) {
        self.ui.tick(now);
        self.ui.update();
    }

    /// Frames for a second and a half, which is longer than anything here
    /// moves, and the last.
    pub(crate) fn settle(&mut self) -> Scene {
        let start = Instant::now();
        let mut last = None;
        for t in (0..=1500).step_by(16) {
            let now = start + Duration::from_millis(t);
            self.ui.animate(now);
            self.ui.update();
            last = Some(self.ui.paint(now));
        }
        last.expect("a frame")
    }

    /// Waits for what a page does off the UI thread (a scan, the decoding
    /// of the pictures a frame then asks for), then plays the frames.
    pub(crate) fn wait(&mut self) -> Scene {
        self.ui.wait_for_images(Duration::from_secs(10));
        self.ui.paint(Instant::now());
        self.ui.wait_for_images(Duration::from_secs(10));
        self.settle()
    }

    /// The popups asked for since the last look.
    pub(crate) fn popups(&mut self) -> Vec<PopupParams> {
        self.ui.update();
        self.ui
            .take_requests()
            .into_iter()
            .filter_map(|r| match r {
                PlatformRequest::ShowPopup(p) => Some(p),
                _ => None,
            })
            .collect()
    }

    /// Shows the menu asked for as a platform would, below its field.
    pub(crate) fn place(&mut self, p: &PopupParams) {
        crate::shot::place(&mut self.ui, p);
        self.ui.update();
    }
}

/// What a window does before its first frame is drawn, in a window of
/// `size` physical pixels at `scale`.
pub(crate) fn first_frame(ui: &mut Ui, size: SizeI, scale: Scale) {
    ui.handle_event(WindowEvent::Resized { size, scale });
    ui.handle_event(WindowEvent::Focused(true));
    // A page's text is in the scene from the second update.
    ui.update();
    ui.animate(Instant::now());
    ui.update();
}

/// The window of `o`, `height` high, at `scale`, as a compositor gives it:
/// in physical pixels, as wide as the frame's pages.
pub(crate) fn rescale(o: &mut Open, scale: Scale, height: i32) {
    o.ui.handle_event(WindowEvent::Resized {
        size: SizeI::new(scale.px(PAGE_W as f32), scale.px(height as f32)),
        scale,
    });
    o.ui.update();
}

/// The runs of text of a scene and of its layers, where they are in the
/// window: [`runs`] leaves a scrolled layer's where they are in it.
pub(crate) fn placed_runs(scene: &Scene) -> Vec<GlyphRun> {
    fn of(scene: &Scene, dx: f32, dy: f32, all: &mut Vec<GlyphRun>) {
        for p in &scene.primitives {
            match p {
                Primitive::Glyphs(g) => {
                    let mut g = g.clone();
                    for glyph in &mut g.glyphs {
                        glyph.x += dx;
                        glyph.y += dy;
                    }
                    all.push(g);
                }
                Primitive::Layer(l) => of(
                    &l.content,
                    dx + l.origin.x as f32,
                    dy + l.origin.y as f32,
                    all,
                ),
                _ => {}
            }
        }
    }
    let mut all = Vec::new();
    of(scene, 0.0, 0.0, &mut all);
    all
}

/// Opens the dropdown that has the keyboard with Down, and shows its menu.
pub(crate) fn open_by_keys(o: &mut Open) {
    o.key(NamedKey::ArrowDown);
    let shown = o.popups();
    assert_eq!(shown.len(), 1, "the menu");
    o.place(&shown[0]);
}

/// The boxes of a scene and of the layers in it, where they are in the
/// window.
pub(crate) fn quads(scene: &Scene) -> Vec<Quad> {
    let mut all = Vec::new();
    for p in &scene.primitives {
        match p {
            Primitive::Quad(q) => all.push(q.clone()),
            Primitive::Layer(l) => all.extend(quads(&l.content).into_iter().map(|mut q| {
                q.rect = q.rect.translate(l.origin.x, l.origin.y);
                q
            })),
            _ => {}
        }
    }
    all
}

/// The runs of text of a scene and of its layers.
pub(crate) fn runs(scene: &Scene) -> Vec<GlyphRun> {
    let mut all = Vec::new();
    for p in &scene.primitives {
        match p {
            Primitive::Glyphs(g) => all.push(g.clone()),
            Primitive::Layer(l) => all.extend(runs(&l.content)),
            _ => {}
        }
    }
    all
}

/// The colour a box's border is painted in: none when it has no width,
/// whatever colour it carries (the style's default, #808080, on a box that
/// never set one).
pub(crate) fn border(q: &Quad) -> Color {
    if q.border_widths == [0; 4] {
        Color::TRANSPARENT.snapped()
    } else {
        q.border_color
    }
}

/// The draws of shaders of a scene and of the layers in it, where they are
/// in the window.
pub(crate) fn shader_rects(scene: &Scene) -> Vec<RectI> {
    let mut all = Vec::new();
    for p in &scene.primitives {
        match p {
            Primitive::Shader(d) => all.push(d.rect),
            Primitive::Layer(l) => all.extend(
                shader_rects(&l.content)
                    .into_iter()
                    .map(|r| r.translate(l.origin.x, l.origin.y)),
            ),
            _ => {}
        }
    }
    all
}

/// The boxes of a token's colour, as they are painted.
pub(crate) fn of(scene: &Scene, hex: u32) -> Vec<RectI> {
    quads(scene)
        .into_iter()
        .filter(|q| q.background == color(hex).snapped() && !q.rect.is_empty())
        .map(|q| q.rect)
        .collect()
}

/// The glyphs `line` is drawn with in monospace at `size`, alone in a
/// window.
pub(crate) fn mono_glyphs(line: &str, size: f32) -> Vec<u32> {
    let line = line.to_owned();
    let mut ui = Ui::new(move || {
        install();
        div().child(mono_text(line, size, TEXT))
    });
    ui.handle_event(WindowEvent::Resized {
        size: SizeI::new(600, 100),
        scale: Scale::ONE,
    });
    ui.update();
    ui.animate(Instant::now());
    ui.update();
    let found = runs(&ui.paint(Instant::now()));
    assert_eq!(found.len(), 1);
    found[0].glyphs.iter().map(|g| g.id).collect()
}

/// Whether a run of `hex` at `size` says `line`, drawn in monospace.
pub(crate) fn says(scene: &Scene, hex: u32, size: f32, line: &str) -> bool {
    let wanted = mono_glyphs(line, size);
    runs(scene).iter().any(|r| {
        r.color == color(hex).snapped()
            && r.size == size
            && r.glyphs.iter().map(|g| g.id).collect::<Vec<_>>() == wanted
    })
}

/// The rows' boxes: `surface` with a border of `line`, [`W`] wide, top to
/// bottom.
pub(crate) fn rows_of(scene: &Scene) -> Vec<RectI> {
    let mut rows: Vec<RectI> = quads(scene)
        .into_iter()
        .filter(|q| {
            q.border_color == color(LINE).snapped()
                && q.border_widths == [1; 4]
                && q.radii == [crate::kit::RADIUS; 4]
                && q.rect.width == W as i32
        })
        .map(|q| q.rect)
        .collect();
    rows.sort_by_key(|r| r.y);
    rows
}

/// The tracks of the compact md3e switches, 40 by 24, top to bottom.
pub(crate) fn tracks(scene: &Scene) -> Vec<Quad> {
    let mut all: Vec<Quad> = quads(scene)
        .into_iter()
        .filter(|q| (q.rect.width, q.rect.height) == (40, 24))
        .collect();
    all.sort_by_key(|q| q.rect.y);
    all
}

/// The track of the one switch there is.
pub(crate) fn track(scene: &Scene) -> Quad {
    let all = tracks(scene);
    assert_eq!(all.len(), 1, "{all:?}");
    all[0].clone()
}

/// Whether a switch is on: its track is `primary` (`red`) while on and
/// `surface_container_highest` (`line`) while off.
pub(crate) fn on(track: &Quad) -> bool {
    let scheme = anti_webui_md3e::color_scheme();
    if track.background == scheme.primary.snapped() {
        true
    } else {
        assert_eq!(track.background, color(LINE).snapped());
        false
    }
}

/// Whether the one switch there is is on.
pub(crate) fn switch_on(scene: &Scene) -> bool {
    on(&track(scene))
}

/// The chips of the choice rows, left to right, and which one is filled:
/// the boxes 32 high and wider than that. md3e's state layer over a chip is
/// a shader (anti-webui-md3e components/surface.rs), not a box, and the
/// compact switch's is 32 by 32.
pub(crate) fn chips(scene: &Scene) -> (Vec<Quad>, Option<usize>) {
    let mut all: Vec<Quad> = quads(scene)
        .into_iter()
        .filter(|q| q.rect.height == 32 && q.rect.width > 32)
        .collect();
    all.sort_by_key(|q| q.rect.x);
    let filled = all
        .iter()
        .position(|q| q.background != Color::TRANSPARENT.snapped());
    (all, filled)
}

/// Where the track of a slider row's md3e slider starts and ends across the
/// window, for the row's box `row`: the slider is 12 in from the row's ends,
/// and its track 2 more (anti-webui-md3e components/slider.rs:16-19).
pub(crate) fn slider_track(row: RectI) -> (f32, f32) {
    (row.x as f32 + 14.0, row.right() as f32 - 14.0)
}

/// How far down a slider row the middle of its band is.
pub(crate) const BAND_Y: f32 = 45.0;

/// Where a slider row's md3e slider takes the pointer for a fraction `t` of
/// its range: on its track, at the middle of its band.
pub(crate) fn slider_at(row: RectI, t: f32) -> (f32, f32) {
    let (start, end) = slider_track(row);
    (start + t * (end - start), row.y as f32 + BAND_Y)
}

/// The settings in the file at `path`.
pub(crate) fn file(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

/// A file's bytes, inode and time of change: all three are the same
/// afterwards only if nothing wrote or replaced the file.
pub(crate) fn stamp(path: &Path) -> (Vec<u8>, u64, i64, i64) {
    let meta = std::fs::metadata(path).unwrap();
    (
        std::fs::read(path).unwrap(),
        meta.ino(),
        meta.mtime(),
        meta.mtime_nsec(),
    )
}

/// What a request of the page's is waiting for.
type Waiting = (String, Value, Box<dyn FnOnce(Reply)>);

/// A stand-in for the session, with no thread and no socket: every request
/// the window makes, and every `settings.apply` it hands on, goes into one
/// log in the order they are made, and waits there until the test answers
/// it ([`FakeSession::answer`]). It follows the link's rules (`ipc::Link`):
/// a request made while not connected is answered at once with
/// `Failed::NotConnected` and not logged, and under `--no-apply` one that
/// does not only read is answered with `Failed::Withheld`. A session is
/// connected at revision `n` with [`FakeSession::connect`].
#[derive(Clone)]
pub(crate) struct FakeSession {
    log: Rc<RefCell<Vec<(String, Value)>>>,
    waiting: Rc<RefCell<Vec<Waiting>>>,
}

impl FakeSession {
    /// Puts the stand-in in place of the link for `o`'s window. What the
    /// window hands on is still kept in `o.written` too.
    pub(crate) fn install(o: &Open) -> FakeSession {
        let fake = FakeSession {
            log: Rc::default(),
            waiting: Rc::default(),
        };
        let state = o.state;
        let asked = fake.clone();
        state.on_request(move |method, params, on_reply| {
            if state.no_apply && !READS.contains(&method) {
                return on_reply(Err(Failed::Withheld));
            }
            if !state.connected.get_untracked() {
                return on_reply(Err(Failed::NotConnected));
            }
            asked
                .log
                .borrow_mut()
                .push((method.to_owned(), params.clone()));
            asked
                .waiting
                .borrow_mut()
                .push((method.to_owned(), params, on_reply));
        });
        let written = o.written.clone();
        state.on_saved(move |settings| {
            written.borrow_mut().push(settings.clone());
            // As the link hands on (`ipc::Link::apply`).
            state.applied.set(Applied::Sent);
            state.request("settings.apply", settings.clone(), move |reply| {
                state.applied.set(applied_of(reply));
            });
        });
        fake
    }

    /// The session connects, at `revision`.
    pub(crate) fn connect(o: &mut Open, revision: u32) {
        o.state.connected.set(true);
        o.state.revision.set(Some(revision));
        o.ui.update();
    }

    /// The methods asked, in order.
    pub(crate) fn methods(&self) -> Vec<String> {
        self.log
            .borrow()
            .iter()
            .map(|(method, _)| method.clone())
            .collect()
    }

    /// The params of every request of `method`, in order.
    pub(crate) fn sent(&self, method: &str) -> Vec<Value> {
        self.log
            .borrow()
            .iter()
            .filter(|(asked, _)| asked == method)
            .map(|(_, params)| params.clone())
            .collect()
    }

    /// Forgets what was asked so far, answered or not.
    pub(crate) fn clear(&self) {
        self.log.borrow_mut().clear();
    }

    /// How many requests of `method` wait for an answer.
    pub(crate) fn waiting(&self, method: &str) -> usize {
        self.waiting
            .borrow()
            .iter()
            .filter(|(asked, _, _)| asked == method)
            .count()
    }

    /// Answers the oldest request of `method` that waits with `reply`.
    pub(crate) fn answer(&self, o: &mut Open, method: &str, reply: Reply) {
        let at = self
            .waiting
            .borrow()
            .iter()
            .position(|(asked, _, _)| asked == method)
            .unwrap_or_else(|| panic!("no {method} waits: {:?}", self.methods()));
        let (_, _, on_reply) = self.waiting.borrow_mut().remove(at);
        on_reply(reply);
        o.ui.update();
    }

    /// Answers every request of `method` that waits with `reply`.
    pub(crate) fn answer_all(&self, o: &mut Open, method: &str, reply: Reply) {
        while self.waiting(method) > 0 {
            self.answer(o, method, reply.clone());
        }
    }

    /// The connection is lost: what waits is forgotten without an answer,
    /// as the link forgets it.
    pub(crate) fn lose(&self, o: &mut Open) {
        let forgotten = self.waiting.take();
        drop(forgotten);
        o.state.revision.set(None);
        o.state.connected.set(false);
        o.ui.update();
    }
}
