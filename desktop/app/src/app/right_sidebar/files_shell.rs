//! Outer right-sidebar shell for Context (`Files`) view and HTML File Mode.
//!
//! Renders Puppy One's auxiliary surface (`AgentBench` / `SourceControl` /
//! `CloudHistory` / `ComputerTools`) using **borrowed** handles to the window's
//! first-class Context and Agent cores. Never owns any kernel entity.
use super::Surface;
use crate::{
    app::fill,
    features::{
        agent_bench::AgentBench,
        computers::ComputerTools,
        source_control::{CloudHistory, SourceControl},
    },
    ui::appearance::ActiveAppearance,
};
use gpui::{prelude::*, *};

/// Dedicated outer right-sidebar view for `WorkspaceView::Files` and File Mode.
pub(super) struct FilesRightShell {
    bench: Entity<AgentBench>,
    source_control: Entity<SourceControl>,
    cloud_history: Entity<CloudHistory>,
    computer_tools: Entity<ComputerTools>,
    surface: Surface,
}

impl FilesRightShell {
    pub fn new(
        bench: Entity<AgentBench>,
        source_control: Entity<SourceControl>,
        cloud_history: Entity<CloudHistory>,
        computer_tools: Entity<ComputerTools>,
        surface: Surface,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&source_control, |_, _, cx| cx.notify()).detach();
        cx.observe(&computer_tools, |_, _, cx| cx.notify()).detach();
        Self {
            bench,
            source_control,
            cloud_history,
            computer_tools,
            surface,
        }
    }

    pub fn set_surface(&mut self, surface: Surface, cx: &mut Context<Self>) {
        if self.surface != surface {
            self.surface = surface;
            cx.notify();
        }
    }
}

impl Render for FilesRightShell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.surface {
            Surface::Git => self
                .source_control
                .clone()
                .cached(fill())
                .into_any_element(),
            Surface::CloudHistory => self.cloud_history.clone().cached(fill()).into_any_element(),
            Surface::ComputerTools => self.computer_tools.clone().into_any_element(),
            Surface::Agent
            | Surface::Files
            | Surface::Preview
            | Surface::Browser
            | Surface::Screen
            | Surface::ComputerSettings => {
                self.bench.clone().cached(fill()).into_any_element()
            }
        };
        div()
            .id("files-right-sidebar")
            .debug_selector(|| "files-right-sidebar".into())
            .size_full()
            .bg(cx.palette().auxiliary())
            .child(content)
    }
}
