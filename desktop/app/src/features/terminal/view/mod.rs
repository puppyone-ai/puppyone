//! `TerminalView`: one PTY session as a GPUI view.
use super::*;
use crate::theme::visuals;
mod input;
mod template;
use crate::features::ui_templates::{self, Skin};
use po_ui_templates::surface::{CursorShape, Region};

pub struct TerminalView {
    pub(super) bench: Option<WeakEntity<crate::features::agent_bench::AgentBench>>,
    skin: std::sync::Arc<Skin>,
    item_title: String,
    allow_new: bool,
    terminal: Terminal,
    parser: vt100::Parser,
    queries: queries::Queries,
    startup: startup::Startup,
    startup_timer: Option<Task<()>>,
    focus: FocusHandle,
    pub running: bool,
    /// A launch or write failure, shown as a dismissible notice
    /// (`launchError`); exits are written into the grid instead.
    failure: Option<String>,
    marked: String,
    grid: Grid,
    /// Scrollback lines above the screen, and when the view last scrolled.
    history: usize,
    scrolled_at: Option<Instant>,
    scrollbar_timer: bool,
    hovered: bool,
    thumb_hover: bool,
    /// Pointer offset into the thumb while it is dragged.
    thumb_drag: Option<f32>,
    /// The link under a plain press, opened if the release lands on it.
    pressed_link: Option<Link>,
    /// Dev-capture output replayed after the first fit.
    #[cfg(feature = "dev-capture")]
    lab_output: Option<&'static [u8]>,
    focused: bool,
    /// xterm shows no cursor until the session is first focused or switches
    /// screens (`isCursorInitialized`).
    cursor_initialized: bool,
    /// The blink phase starts here (focus, input and output restart it).
    blink_since: Instant,
    blinking: bool,
    bounds: Bounds<Pixels>,
    selection: Option<Selection>,
    selecting: bool,
    mouse_button: Option<u8>,
    last_mouse: Option<CellPoint>,
    hover_link: Option<Link>,
    scroll_pixels: f32,
    /// Agent CLI activity (`TerminalActivityController`), its pending idle
    /// timer and the last OSC title seen.
    activity: TerminalActivity,
    activity_timer: bool,
    title: String,
    /// The shell hosting the session (`inputShell`), for path quoting.
    shell: String,
    /// `terminal.dropFailed` after a refused drop, until dismissed.
    drop_failed: bool,
    /// Starts the session again once it exited (the same launcher in the
    /// same folder), with the view's wake; `None` for one that cannot.
    relaunch: Option<Rc<dyn Fn(Wake) -> Terminal>>,
    wake: Option<Wake>,
    agent: bool,
}
impl TerminalView {
    /// `launcher`: `shell`, or the local Agent id whose CLI `executable` is,
    /// run with `args` after its own (its sign-in: `cursor-agent login`); the
    /// shell ignores them.
    pub fn new(
        root: PathBuf,
        launcher: &'static str,
        args: &'static [&'static str],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let agent = launcher != "shell";
        let colors = queries::default_colors(&cx.palette());
        let owner = crate::features::agent_presence::owner(window);
        let begin: Rc<dyn Fn(Wake) -> Terminal> = Rc::new(move |wake| {
            Terminal::spawn_shell_prepared(root.clone(), launcher, wake, owner.clone(), move || {
                let agent = if launcher == "shell" {
                    None
                } else {
                    #[cfg(test)]
                    crate::features::computers::install_server_bootstrap();
                    let mut launch =
                        po_client::application::local_agent_ports::resolve_terminal_launch_now(
                            launcher,
                        )?;
                    launch.args.extend(args.iter().map(|arg| (*arg).to_owned()));
                    Some(launch.into_shell_agent())
                };
                crate::platform::terminal::shell::ShellHost::system(agent.as_ref())
                    .map(|host| host.with_colors(colors))
            })
        });
        Self::start_relaunchable(begin, agent, window, cx)
    }
    /// A session `begin` starts, and starts again once it ended.
    pub fn start_relaunchable(
        begin: Rc<dyn Fn(Wake) -> Terminal>,
        agent: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let relaunch = begin.clone();
        let mut view = Self::start(move |wake| begin(wake), agent, window, cx);
        view.relaunch = Some(relaunch);
        view
    }
    /// A session `begin` starts with the view's wake: a local PTY, or one
    /// bridged to a process elsewhere (another computer's folder).
    pub fn start(
        begin: impl FnOnce(Wake) -> Terminal,
        agent: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (wake, rx) = Wake::channel();
        cx.spawn_in(window, async move |this, cx| {
            while rx.recv().await.is_ok() {
                if this
                    .update_in(cx, |s, _, cx| {
                        while let Ok(e) = s.terminal.events.try_recv() {
                            match e {
                                Event::Started { input_shell } => {
                                    s.shell = input_shell;
                                    s.begin_startup(cx);
                                }
                                Event::Data(bytes) => {
                                    s.startup.observe(&bytes);
                                    if !s.startup.covered() {
                                        s.startup_timer.take();
                                    }
                                    let palette = s.terminal_palette(cx.palette());
                                    let handled = s.queries.colors(&bytes, &palette);
                                    // Replies enter this session's input queue before output
                                    // reaches its screen or the next paint notification.
                                    let answered = handled
                                        .replies
                                        .into_iter()
                                        .all(|reply| s.terminal.input(reply).is_ok());
                                    let bytes = if answered { handled.output } else { bytes };
                                    s.hover_link = None;
                                    s.restart_blink(cx);
                                    let screen = s.parser.screen().alternate_screen();
                                    s.parser.process(&bytes);
                                    if s.parser.screen().alternate_screen() != screen {
                                        s.cursor_initialized = true;
                                        // The other buffer has none of it.
                                        s.selection = None;
                                        s.selecting = false;
                                    }
                                    let history = history(&mut s.parser);
                                    // A selection follows its rows as output
                                    // scrolls, until they leave the scrollback.
                                    if s.selection
                                        .is_some_and(|sel| !sel.alive(s.parser.screen(), history))
                                    {
                                        s.selection = None;
                                        s.selecting = false;
                                    }
                                    if history != s.history {
                                        s.history = history;
                                        s.mark_scrolled(cx);
                                    }
                                    for reply in s.queries.process(&bytes, s.parser.screen()) {
                                        let _ = s.terminal.input(reply);
                                    }
                                    if s.activity.note_output(Instant::now(), bytes.len()) {
                                        s.watch_activity(cx);
                                    }
                                    if s.parser.screen().title() != s.title {
                                        s.title = s.parser.screen().title().to_owned();
                                        s.activity.note_title(&s.title);
                                    }
                                }
                                Event::Error(e) => {
                                    s.startup.settle();
                                    s.startup_timer.take();
                                    s.parser.process(&s.queries.flush_colors());
                                    s.parser.process(&system_line(&e));
                                    s.failure = Some(e);
                                    s.running = false;
                                    s.activity.reset();
                                }
                                Event::Exit(code) => {
                                    s.startup.settle();
                                    s.startup_timer.take();
                                    s.parser.process(&s.queries.flush_colors());
                                    s.activity.reset();
                                    let text = tf(
                                        "terminal.processExitedCode",
                                        &[("code", (code as i64).into())],
                                    );
                                    s.parser.process(b"\r\n");
                                    s.parser.process(&system_line(&text));
                                    if s.relaunch.is_some() {
                                        s.parser.process(&system_line(crate::localization::t(
                                            "puppytwo.terminal.restartHint",
                                        )));
                                    }
                                    s.running = false;
                                }
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let terminal = begin(wake.clone());
        let mut view = Self::assemble(terminal, agent, true, cx);
        view.wake = Some(wake);
        if agent {
            view.startup = startup::Startup::agent();
        }
        cx.on_focus(&view.focus, window, |s, _, cx| {
            s.focused = true;
            s.cursor_initialized = true;
            s.restart_blink(cx);
        })
        .detach();
        cx.on_blur(&view.focus, window, |s, _, cx| {
            s.focused = false;
            cx.notify();
        })
        .detach();
        // A blurred window dims the selection of a terminal kept on screen.
        cx.observe_window_activation(window, |_, _, cx| cx.notify())
            .detach();
        view
    }
    fn assemble(terminal: Terminal, agent: bool, running: bool, cx: &mut Context<Self>) -> Self {
        Self {
            terminal,
            parser: vt100::Parser::new(24, 80, SCROLLBACK),
            queries: queries::Queries::default(),
            startup: startup::Startup::default(),
            startup_timer: None,
            focus: cx.focus_handle(),
            #[cfg(feature = "dev-capture")]
            lab_output: None,
            focused: false,
            cursor_initialized: false,
            blink_since: Instant::now(),
            blinking: false,
            running,
            failure: None,
            marked: String::new(),
            grid: Grid::default(),
            skin: ui_templates::official(),
            bench: None,
            item_title: String::new(),
            allow_new: false,
            history: 0,
            scrolled_at: None,
            scrollbar_timer: false,
            hovered: false,
            thumb_hover: false,
            thumb_drag: None,
            pressed_link: None,
            bounds: Bounds::default(),
            selection: None,
            selecting: false,
            mouse_button: None,
            last_mouse: None,
            hover_link: None,
            scroll_pixels: 0.,
            activity: TerminalActivity::new(agent),
            activity_timer: false,
            title: String::new(),
            // Agent CLIs run inside the same login shell host.
            shell: crate::platform::terminal::shell::ShellHost::system(None)
                .map(|host| host.display_shell)
                .unwrap_or_else(|_| std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into())),
            drop_failed: false,
            relaunch: None,
            wake: None,
            agent,
        }
    }
    /// Whether the session ended and can start again.
    pub fn can_restart(&self) -> bool {
        !self.running && self.relaunch.is_some() && self.wake.is_some()
    }
    /// An ended session starts again in place: the same launcher in the
    /// same folder, below what the screen already shows.
    pub fn restart(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.can_restart() {
            return false;
        }
        let (Some(relaunch), Some(wake)) = (self.relaunch.clone(), self.wake.clone()) else {
            return false;
        };
        self.terminal = relaunch(wake);
        // The new process starts at the size the screen already has.
        let (rows, cols) = self.parser.screen().size();
        self.terminal.resize(rows, cols);
        self.running = true;
        self.failure = None;
        self.startup = if self.agent {
            startup::Startup::agent()
        } else {
            startup::Startup::default()
        };
        self.startup_timer = None;
        self.activity.reset();
        self.parser.process(b"\r\n");
        cx.notify();
        true
    }
    fn begin_startup(&mut self, cx: &mut Context<Self>) {
        if let Some(timeout) = self.startup.begin() {
            self.startup_timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(timeout).await;
                let _ = this.update(cx, |s, cx| {
                    s.startup.settle();
                    s.startup_timer.take();
                    cx.notify();
                });
            }));
        }
    }
    /// Show the cursor and blink from now while focused.
    fn restart_blink(&mut self, cx: &mut Context<Self>) {
        self.blink_since = Instant::now();
        if !self.focused || std::mem::replace(&mut self.blinking, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(BLINK).await;
                let keep = this
                    .update(cx, |s, cx| {
                        cx.notify();
                        s.focused && s.blink_since.elapsed() < BLINK_IDLE
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
            let _ = this.update(cx, |s, cx| {
                s.blinking = false;
                cx.notify();
            });
        })
        .detach();
    }
    fn cursor_shown(&self) -> bool {
        let elapsed = self.blink_since.elapsed();
        elapsed >= BLINK_IDLE || (elapsed.as_millis() / BLINK.as_millis()).is_multiple_of(2)
    }
    /// `markScrollbarActive`: the thumb shows, then fades after the idle
    /// delay.
    fn mark_scrolled(&mut self, cx: &mut Context<Self>) {
        self.scrolled_at = Some(Instant::now());
        if std::mem::replace(&mut self.scrollbar_timer, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(Some(at)) = this.read_with(cx, |s, _| s.scrolled_at) else {
                    break;
                };
                let deadline = at + SCROLLBAR_IDLE;
                let now = Instant::now();
                if deadline <= now {
                    break;
                }
                cx.background_executor().timer(deadline - now).await;
            }
            let _ = this.update(cx, |s, cx| {
                s.scrollbar_timer = false;
                cx.notify();
            });
        })
        .detach();
    }
    fn scrollbar_active(&self) -> bool {
        self.hovered
            || self.thumb_drag.is_some()
            || self
                .scrolled_at
                .is_some_and(|at| at.elapsed() < SCROLLBAR_IDLE)
    }
    /// The scrollbar lane: the session's right edge, inside the vertical
    /// padding.
    fn lane(&self) -> (f32, f32) {
        (
            f32::from(self.bounds.origin.y),
            f32::from(self.bounds.size.height).max(0.),
        )
    }
    fn in_lane(&self, position: Point<Pixels>) -> bool {
        self.history > 0
            && f32::from(position.x) >= f32::from(self.bounds.right()) - SCROLLBAR_LANE
            && self.bounds.contains(&position)
    }
    fn thumb_rect(&self) -> Option<(f32, f32)> {
        let rows = self.parser.screen().size().0;
        thumb(
            self.lane(),
            rows,
            self.history,
            self.parser.screen().scrollback(),
        )
    }
    /// Scroll so the thumb's top sits at `top`.
    fn drag_thumb(&mut self, top: f32) {
        let (lane_top, height) = self.lane();
        let Some((_, length)) = self.thumb_rect() else {
            return;
        };
        let travel = (height - length).max(1.);
        let position = ((top - lane_top) / travel).clamp(0., 1.);
        let offset = ((1. - position) * self.history as f32).round() as usize;
        self.parser.set_scrollback(offset);
        self.hover_link = None;
    }
    /// `resolveTerminalDropPaths` + `quoteTerminalPaths`: dropped files and
    /// workspace entries become literal arguments at the prompt (no Enter).
    pub fn insert_paths(
        &mut self,
        paths: Option<Vec<PathBuf>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let quoted = paths
            .filter(|paths| !paths.is_empty() && self.running)
            .and_then(|paths| interaction::quote_paths(&paths, &self.shell).ok());
        match quoted {
            Some(text) => {
                self.drop_failed = false;
                self.input(text.into_bytes(), cx);
                self.focus.focus(window, cx);
            }
            None => {
                self.drop_failed = true;
                cx.notify();
            }
        }
    }
    /// Dev-capture: a shell session replaying `fixtures/terminal-session.ansi`
    /// (the product reference streams the same bytes) once the first fit
    /// has sized the grid, as a PTY's output would arrive.
    #[cfg(feature = "dev-capture")]
    pub fn lab_fixture(cx: &mut Context<Self>) -> Self {
        let mut view = Self::assemble(Terminal::disconnected_for_test(), false, true, cx);
        view.lab_output = Some(include_bytes!(
            "../../../../../../fixtures/terminal-session.ansi"
        ));
        view
    }
    /// Dev-capture: an Agent CLI whose title reports work.
    #[cfg(feature = "dev-capture")]
    pub fn lab_busy_agent(&mut self) {
        self.activity = TerminalActivity::new(true);
        self.activity.note_title("⠋ claude");
        self.running = true;
    }
    /// `readTerminalTheme` with xterm's inactive selection: the active pair
    /// only in the focused terminal of the focused window.
    fn selection_paint(&self, t: &Theme, window: &Window) -> Rgba {
        if self.focused && window.is_window_active() {
            t.terminal_selection
        } else {
            t.terminal_selection_inactive
        }
    }
    /// The session status, including the Agent's first-paint wait.
    pub fn status(&self) -> SessionStatus {
        if self.startup.covered() {
            return SessionStatus::Starting;
        }
        match (self.running, self.failure.is_some()) {
            (true, _) => SessionStatus::Running,
            (false, true) => SessionStatus::Error,
            (false, false) => SessionStatus::Exited,
        }
    }
    /// Work is going on: a command holds the shell's foreground, or an
    /// Agent CLI is busy. A shell waiting at its prompt is not busy.
    pub fn busy(&self) -> bool {
        self.running && (self.terminal.foreground_job() || self.agent_active())
    }
    /// `TerminalSessionHeaderStatus`: an Agent CLI that is running and busy.
    pub fn agent_active(&self) -> bool {
        if self.startup.covered() {
            return true;
        }
        self.running && self.activity.active(Instant::now())
    }
    /// Re-render once the output signal lapses (`OUTPUT_IDLE_MS`).
    fn watch_activity(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.activity_timer, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(deadline) = this.read_with(cx, |s, _| s.activity.output_deadline()) else {
                    return;
                };
                let now = Instant::now();
                match deadline {
                    Some(deadline) if deadline > now => {
                        cx.background_executor().timer(deadline - now).await;
                    }
                    _ => break,
                }
            }
            let _ = this.update(cx, |s, cx| {
                s.activity_timer = false;
                cx.notify();
            });
        })
        .detach();
    }
}
impl TerminalView {
    /// `FloatingNoticeStack placement="top"` in the Right Sidebar meta role.
    fn notices(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::ui::components::{FloatingNotice, NoticePlacement, NoticeStack, NoticeTone};
        let ty = crate::theme::ty();
        let (size, line) = (ty.right.meta, ty.right.meta_line_height);
        let entity = cx.entity();
        let mut stack = NoticeStack::new(NoticePlacement::Top, 8., 12., 0.);
        if let Some(failure) = self.failure.clone() {
            let entity = entity.clone();
            stack = stack.child(
                FloatingNotice::new("terminal-launch-failed", failure)
                    .tone(NoticeTone::Danger)
                    .text(size, line)
                    .on_dismiss(move |_, cx| {
                        entity.update(cx, |s, cx| {
                            s.failure = None;
                            cx.notify();
                        })
                    }),
            );
        }
        if self.drop_failed {
            stack = stack.child(
                FloatingNotice::new("terminal-drop-failed", tr("terminal.dropFailed"))
                    .tone(NoticeTone::Danger)
                    .text(size, line)
                    .on_dismiss(move |_, cx| {
                        entity.update(cx, |s, cx| {
                            s.drop_failed = false;
                            cx.notify();
                        })
                    }),
            );
        }
        stack
    }
}
impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Render for TerminalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.terminal_palette(cx.palette());
        let theme = self.skin.layout(Region::TerminalTheme);
        let shape = theme
            .metrics
            .terminal
            .as_ref()
            .map(|p| p.shape)
            .unwrap_or_default();
        let entity = cx.entity();
        let paint_entity = entity.clone();
        let frame = v_flex()
            .relative()
            .size_full()
            .min_h_0()
            .text_color(t.terminal_fg)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|s, _: &crate::ui::input::Paste, _, cx| s.paste(cx)))
            .on_action(cx.listener(|s, _: &crate::ui::input::Copy, _, cx| s.copy(cx)))
            .on_action(cx.listener(|s, _: &crate::ui::input::SelectAll, _, cx| s.select_all(cx)))
            .on_action(|_: &crate::ui::input::Undo, _, _| {})
            .on_action(|_: &crate::ui::input::Redo, _, _| {});
        let surface = div()
            .id("terminal-surface")
            .relative()
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(crate::theme::alpha(t.accent, 0.06)))
            .drag_over::<crate::ui::resource_drag::ResourceDrag>(move |s, _, _, _| {
                s.bg(crate::theme::alpha(t.accent, 0.06))
            })
            .on_drop(cx.listener(|s, paths: &ExternalPaths, window, cx| {
                s.insert_paths(Some(paths.paths().to_vec()), window, cx);
                cx.stop_propagation();
            }))
            .on_drop(cx.listener(
                |s, drag: &crate::ui::resource_drag::ResourceDrag, window, cx| {
                    s.insert_paths(drag.local_paths(), window, cx);
                    cx.stop_propagation();
                },
            ))
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .when(self.hover_link.is_some(), |d| d.cursor_pointer())
            .on_hover(cx.listener(|s, hovered: &bool, _, cx| {
                s.hovered = *hovered;
                if !*hovered {
                    s.thumb_hover = false;
                }
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Middle, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Right, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_scroll_wheel(cx.listener(Self::scroll))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let grid = Grid::measure(
                            window,
                            cx,
                            entity.read(cx).skin.layout(Region::TerminalTheme),
                        );
                        entity.update(cx, |s, cx| {
                            s.bounds = bounds;
                            let (rows, cols) = fit(
                                f32::from(bounds.size.width),
                                f32::from(bounds.size.height),
                                &grid,
                            );
                            s.grid = grid;
                            if s.parser.screen().size() != (rows, cols) {
                                s.activity.begin_presentation_refresh(Instant::now());
                                s.selection = None;
                                s.hover_link = None;
                                s.parser.set_size(rows, cols);
                                s.terminal.resize(rows, cols);
                                if s.skin
                                    .root(Region::Terminal)
                                    .find(po_ui_templates::surface::Slot::Dimensions)
                                    .is_some()
                                {
                                    cx.notify();
                                }
                            }
                            #[cfg(feature = "dev-capture")]
                            if let Some(output) = s.lab_output.take() {
                                s.parser.process(output);
                                s.history = history(&mut s.parser);
                            }
                        });
                    },
                    move |bounds, _, window, cx| {
                        let s = paint_entity.read(cx);
                        let focus = s.focus.clone();
                        let screen = s.parser.screen();
                        let marked = s.marked.clone();
                        let grid = s.grid.clone();
                        let scrollbar = s
                            .scrollbar_active()
                            .then(|| s.thumb_rect())
                            .flatten()
                            .map(|thumb| (thumb, s.thumb_hover || s.thumb_drag.is_some()));
                        // xterm's canvas sits on whole device pixels, so
                        // every row and glyph does too.
                        let scale = window.scale_factor();
                        let snap = |v: Pixels| px((f32::from(v) * scale).round() / scale);
                        let origin = point(snap(bounds.origin.x), snap(bounds.origin.y));
                        let (rows, cols) = screen.size();
                        let selection_paint = s.selection_paint(&t, window);
                        let painted: Vec<Vec<CellPaint>> = (0..rows)
                            .map(|r| {
                                (0..cols)
                                    .filter_map(|c| {
                                        CellPaint::of(
                                            &t,
                                            &grid,
                                            screen,
                                            r,
                                            c,
                                            s.selection
                                                .is_some_and(|selection| {
                                                    selection.contains(screen, r, c)
                                                })
                                                .then_some(selection_paint),
                                            s.hover_link.as_ref().is_some_and(|l| l.contains(r, c)),
                                        )
                                    })
                                    .collect()
                            })
                            .collect();
                        let (cursor_row, cursor_col) = screen.cursor_position();
                        let blink_shown = s.cursor_shown();
                        // xterm block cursor: the covered glyph is
                        // redrawn in the background colour.
                        let cursor = (s.cursor_initialized
                            && screen.scrollback() == 0
                            && !screen.hide_cursor())
                        .then(|| {
                            CellPaint::of(&t, &grid, screen, cursor_row, cursor_col, None, false)
                                .map(|cell| CellPaint {
                                    fg: ground(&t),
                                    bg: None,
                                    underline: false,
                                    ..cell
                                })
                        });
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, paint_entity.clone()),
                            cx,
                        );
                        for (r, cells) in painted.iter().enumerate() {
                            paint_cells(
                                window,
                                &grid,
                                origin + point(px(0.), px(r as f32 * grid.cell_h)),
                                cells,
                            );
                        }
                        if let Some(cursor) = cursor {
                            let row = origin + point(px(0.), px(cursor_row as f32 * grid.cell_h));
                            let block = Bounds::new(
                                row + point(px(cursor_col as f32 * grid.cell_w), px(0.)),
                                size(px(grid.cell_w), px(grid.cell_h)),
                            );
                            if !focus.is_focused(window) {
                                // `cursorInactiveStyle: outline`.
                                window.paint_quad(outline(
                                    block,
                                    t.terminal_cursor,
                                    BorderStyle::Solid,
                                ));
                            } else if blink_shown {
                                let mut rect = block;
                                match shape {
                                    CursorShape::Block => (),
                                    CursorShape::Bar => rect.size.width = px(2.),
                                    CursorShape::Underline => {
                                        rect.origin.y += rect.size.height - px(2.);
                                        rect.size.height = px(2.);
                                    }
                                }
                                window.paint_quad(fill(rect, t.terminal_cursor));
                                if shape == CursorShape::Block
                                    && let Some(cell) = cursor
                                {
                                    paint_cells(window, &grid, row, &[cell]);
                                }
                            }
                        }
                        let (r, c) = (cursor_row, cursor_col);
                        if !marked.is_empty() {
                            let text = marked.clone();
                            let line = window.text_system().shape_line(
                                text.into(),
                                px(grid.size),
                                &[TextRun {
                                    len: marked.len(),
                                    font: grid.font.clone(),
                                    color: t.focus.into(),
                                    background_color: Some(ground(&t).into()),
                                    underline: None,
                                    strikethrough: None,
                                }],
                                None,
                            );
                            let _ = line.paint(
                                origin
                                    + point(px(c as f32 * grid.cell_w), px(r as f32 * grid.cell_h)),
                                px(grid.cell_h),
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        }
                        if let Some(((top, length), hot)) = scrollbar {
                            window.paint_quad(
                                fill(
                                    Bounds::new(
                                        point(
                                            bounds.right() - px(THUMB_INSET + THUMB_WIDTH),
                                            px(top),
                                        ),
                                        size(px(THUMB_WIDTH), px(length)),
                                    ),
                                    if hot {
                                        t.scrollbar_thumb_hover
                                    } else {
                                        t.scrollbar_thumb
                                    },
                                )
                                .corner_radii(px(THUMB_WIDTH / 2.)),
                            );
                        }
                    },
                )
                .size_full(),
            );
        self.render_terminal_page(frame, surface.into_any_element(), &t, cx)
            .when(self.startup.covered(), |d| {
                d.child(
                    div()
                        .id("terminal-startup-cover")
                        .occlude()
                        .debug_selector(|| "terminal-startup-cover".into())
                        .absolute()
                        .inset_0()
                        .bg(ground(&t))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(visuals::terminal().status_gap))
                        .child(crate::ui::components::Spinner::new(
                            "terminal-startup-spinner",
                            t.border,
                            t.muted,
                        ))
                        .child(tr("terminal.launcher.launching")),
                )
            })
            .child(self.notices(cx))
    }
}
pub(super) fn mouse_button(button: MouseButton) -> Option<u8> {
    match button {
        MouseButton::Left => Some(0),
        MouseButton::Middle => Some(1),
        MouseButton::Right => Some(2),
        _ => None,
    }
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        *actual = Some(range);
        Some(self.marked.clone())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let n = self.marked.encode_utf16().count();
        Some(UTF16Selection {
            range: n..n,
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.marked.is_empty()).then(|| 0..self.marked.encode_utf16().count())
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked.clear();
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Function-key text is the key itself, replayed as its escape
        // sequence through key dispatch, never bytes for the shell.
        if crate::ui::ime::intercept_function_key(text, window, cx) {
            return;
        }
        self.marked.clear();
        self.input(text.as_bytes().to_vec(), cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.startup.covered() {
            return;
        }
        if crate::ui::ime::intercept_function_key(text, window, cx) {
            return;
        }
        self.marked = text.into();
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (r, c) = self.parser.screen().cursor_position();
        Some(Bounds::new(
            self.bounds.origin
                + point(
                    px(c as f32 * self.grid.cell_w),
                    px(r as f32 * self.grid.cell_h),
                ),
            size(px(self.grid.cell_w), px(self.grid.cell_h)),
        ))
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(0)
    }
}

/// Window tests read the screen and type into the session.
#[cfg(test)]
impl TerminalView {
    pub fn screen_text(&self) -> String {
        self.parser.screen().contents()
    }
    pub fn type_text(&self, text: &str) {
        let _ = self.terminal.input(text.as_bytes().to_vec());
    }
}
#[cfg(test)]
#[path = "."]
mod integration_tests {
    #[allow(unused_imports)]
    use super::*;

    #[path = "../../../../../../tests/regression/terminal/integration/po_app/terminal/view/startup_tests.rs"]
    mod startup_tests;
    #[path = "../../../../../../tests/regression/terminal/integration/po_app/terminal/view/tests.rs"]
    mod tests;
}
