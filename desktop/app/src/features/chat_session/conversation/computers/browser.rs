//! Browse one explicitly selected read grant. Only the selected file is read.
//! Closing the menu drops the view and cancels delivery to the draft.
use super::{
    DraftComputer,
    picker::{MenuKey, highlight, hint, icon, item},
};
use crate::{
    features::{chat_session::AgentTheme, computers::AttachmentRoot},
    localization::t,
    model::Node,
    ui::appearance::ActiveAppearance,
    workspace::Workspace,
};
use gpui::{prelude::*, *};
use std::{path::PathBuf, sync::Arc};

pub(crate) struct Attachment {
    pub name: String,
    pub bytes: Arc<Vec<u8>>,
}

pub(super) struct Browser {
    root: AttachmentRoot,
    ws: Option<Arc<Workspace>>,
    path: PathBuf,
    nodes: Vec<Node>,
    cursor: usize,
    scroll: UniformListScrollHandle,
    task: Option<Task<()>>,
    failure: Option<&'static str>,
}
impl EventEmitter<Attachment> for Browser {}

impl DraftComputer {
    pub(crate) fn browsing(&self, source: EntityId) -> bool {
        self.browser
            .as_ref()
            .is_some_and(|browser| browser.entity_id() == source)
    }

    pub(crate) fn browse<V: 'static>(
        &mut self,
        root: AttachmentRoot,
        window: &mut Window,
        cx: &mut Context<V>,
        receive: impl Fn(&mut V, EntityId, &Attachment, &mut Window, &mut Context<V>) + 'static,
    ) {
        let browser = cx.new(|cx| {
            let mut view = Browser {
                ws: root.open(cx),
                root,
                path: PathBuf::new(),
                nodes: Vec::new(),
                cursor: 0,
                scroll: Default::default(),
                task: None,
                failure: None,
            };
            view.load(None, cx);
            view
        });
        cx.subscribe_in(
            &browser,
            window,
            move |this, source, file: &Attachment, window, cx| {
                if source.read(cx).root.current(cx) {
                    receive(this, source.entity_id(), file, window, cx);
                    cx.notify();
                }
            },
        )
        .detach();
        self.browser = Some(browser);
    }
}

impl Browser {
    pub(super) fn title(&self) -> String {
        self.path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.root.name.clone())
    }
    pub(super) fn up(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.path.pop() {
            return false;
        }
        self.load(None, cx);
        true
    }
    // False returns to the project's folder list.
    pub(super) fn navigate(&mut self, key: &MenuKey, cx: &mut Context<Self>) -> bool {
        if matches!(key, MenuKey::Back) {
            return self.up(cx);
        }
        let count = self.nodes.len();
        if count == 0 {
            return true;
        }
        match key {
            MenuKey::Up | MenuKey::Down => {
                let step = if matches!(key, MenuKey::Up) {
                    count - 1
                } else {
                    1
                };
                self.cursor = (self.cursor + step) % count;
                self.scroll
                    .scroll_to_item(self.cursor, ScrollStrategy::Nearest);
                cx.notify();
            }
            MenuKey::Accept => self.open(self.cursor, cx),
            MenuKey::Expand if self.nodes[self.cursor].folder => self.open(self.cursor, cx),
            _ => {}
        }
        true
    }

    fn open(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(node) = self.nodes.get(i).cloned() else {
            return;
        };
        if node.folder {
            self.path = node.path.clone();
        }
        self.load((!node.folder).then_some(node), cx);
    }

    fn load(&mut self, file: Option<Node>, cx: &mut Context<Self>) {
        self.cursor = 0;
        self.scroll = Default::default();
        cx.notify();
        self.nodes.clear();
        self.task = None;
        self.failure = None;
        let Some(ws) = self.ws.clone().filter(|_| self.root.current(cx)) else {
            self.failure = Some(t("agent.computer.unavailable"));
            return;
        };
        let path = self.path.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    if let Some(file) = file {
                        let bytes = ws.transfer_file(&file.path)?.read()?;
                        Ok::<_, crate::workspace::Error>((
                            Vec::new(),
                            Some(Attachment {
                                name: file.name,
                                bytes: Arc::new(bytes.to_vec()),
                            }),
                        ))
                    } else {
                        Ok((ws.list(&path)?, None))
                    }
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.task = None;
                if !view.root.current(cx) {
                    view.failure = Some(t("agent.computer.unavailable"));
                } else {
                    match result {
                        Ok((_, Some(file))) => cx.emit(file),
                        Ok((nodes, None)) => view.nodes = nodes,
                        Err(_) => view.failure = Some(t("agent.reference.resourceUnavailable")),
                    }
                }
                cx.notify();
            });
        }));
    }
}

impl Render for Browser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = AgentTheme::new(&cx.palette());
        if !self.root.current(cx) {
            return hint(t("agent.computer.unavailable"), &a).into_any_element();
        }
        if self.task.is_some() {
            return hint("…", &a).into_any_element();
        }
        if self.nodes.is_empty() {
            return hint(
                self.failure.unwrap_or_else(|| t("puppytwo.sidebar.empty")),
                &a,
            )
            .into_any_element();
        }
        let len = self.nodes.len();
        uniform_list(
            ("computer-files", self.path.components().count()),
            len,
            cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
                let hover = a.row_hover;
                let selected = highlight(&a);
                range
                    .filter_map(|i| {
                        let node = view.nodes.get(i)?.clone();
                        Some(
                            item()
                                .id(("computer-file", i))
                                .debug_selector(move || format!("computer-file-{i}"))
                                .cursor_pointer()
                                .when(view.cursor == i, |r| r.bg(selected))
                                .when(view.cursor != i, |r| r.hover(move |s| s.bg(hover)))
                                .child(icon(if node.folder { "folder-open" } else { "file" }, &a))
                                .child(div().flex_1().min_w_0().truncate().child(node.name.clone()))
                                .when(node.folder, |row| row.child(icon("chevron-right", &a)))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.open(i, cx);
                                })),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .w_full()
        .track_scroll(&self.scroll)
        .h(px(32. * len.min(7) as f32))
        .into_any_element()
    }
}
