//! `AgentActivityShell` and `AgentToolActivityGroup` in the transcript: quiet
//! single-line steps with uniform left tool icons, right-side hover chevrons,
//! unified folded groups (`Explored` / `Ran N commands`), and borderless 12px
//! expanded detail blocks.
use super::super::activity::agent_activity_views::{
    ActivityShell, ActivityView, ShellDetail, StepSubject, activity_view,
};
use super::super::activity::agent_tool_steps::{AgentToolStepSegment, agent_tool_step_segments};
use super::super::activity::folding_policy::StepGroupKind;
use super::super::activity::viewed_images::render_viewed_images_strip;
use super::super::elements::{
    OpenFile, StepLine, StepTitle, ToggleDetailKey, ToggleLines, command_card, command_group_icon,
    context_divider, disclosure_reveal, evidence_detail, explore_icon, metadata_element, plan_list,
    prose_branch, step_icon, step_line, subject_element, work_summary_line,
};
use super::super::markdown;
use super::super::theme::AgentTheme;
use super::super::tool_group_presentation::{live_preview, progress_summary, single_bucket};
use super::view::{TranscriptEvent, TranscriptModel, TranscriptView, on_transcript_click};
use crate::agent::contract::dto::Part;
use crate::theme;
use crate::theme::visuals;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Icon;
use crate::ui::rich_text::RichText;
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use std::rc::Rc;
use std::sync::Arc;

type CopyHandler = std::rc::Rc<dyn Fn(String, &mut Window, &mut App)>;

impl TranscriptModel {
    /// An activity part standalone, as a tool-group step, or nested inside an
    /// expanded group.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_activity(
        &mut self,
        row_index: usize,
        row_id: &str,
        part: &Part,
        in_group: bool,
        nested: bool,
        weak: &WeakEntity<TranscriptView>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        match activity_view(part) {
            ActivityView::Hidden => div().into_any_element(),
            ActivityView::ContextDivider(label) => context_divider(label.into(), &a),
            ActivityView::Notice { error, label } => h_flex()
                .mx(px(visuals::spacing().content))
                .mb(px(visuals::spacing().inline))
                .gap(px(visuals::tools().step_gap))
                .text_size(px(visuals::tools().detail_font))
                .text_color(if error {
                    palette.danger
                } else {
                    palette.warning
                })
                .child(
                    Icon::new("circle-alert")
                        .with_size(px(12.))
                        .color(if error {
                            palette.danger
                        } else {
                            palette.warning
                        }),
                )
                .child(div().min_w_0().whitespace_normal().child(label))
                .into_any_element(),
            ActivityView::Shell(shell) => self.render_shell(
                row_index, row_id, part, &shell, in_group, nested, weak, window, cx,
            ),
        }
    }

    /// `AgentActivityShell`: a quiet step line whose detail opens beneath it.
    #[allow(clippy::too_many_arguments)]
    fn render_shell(
        &mut self,
        row_index: usize,
        row_id: &str,
        part: &Part,
        shell: &ActivityShell,
        in_group: bool,
        nested: bool,
        weak: &WeakEntity<TranscriptView>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let part_id = part.id.clone();
        let key = format!("{row_id}:{part_id}");
        let disclosure_key = format!("tool-step:{key}");
        let has_detail = shell.has_detail();
        let group_hit = in_group && self.group_selected.get(row_id) == Some(&part_id);
        let expanded = if group_hit {
            true
        } else {
            self.expanded.contains(&key) != shell.default_expanded
        };
        let step_open = expanded && has_detail;
        let disclosure = self.disclosures.frame(&disclosure_key, step_open);
        let detail_height = self.disclosures.height_slot(&disclosure_key);
        use crate::features::chat_session::domain::activity_presentation::format_agent_duration;
        use crate::features::ui_templates as parts;
        use po_ui_templates::surface::{Region, Slot};
        let root = self.skin.root(Region::Activity);
        let custom = root.find(Slot::ActivityTitle).is_some();
        let template = super::activity_template::layout(&self.skin, shell);
        let title = StepTitle {
            text: &shell.title,
            moving: self
                .tool_focus
                .as_deref()
                .filter(|id| *id == part_id && !cx.reduce_motion() && !self.reduce_motion),
        };
        let line = if let Some(render) = self.skin.regions.activity {
            use super::activity_template::{kind, step_status};
            let mut ui = po_ui_templates::native::ActivityUi {
                inks: parts::inks(&palette),
                kind: kind(shell),
                status: step_status(shell),
                expanded: step_open,
                expandable: has_detail,
                duration_ms: part
                    .duration_ms
                    .or_else(|| part.detail.view().finite("durationMs"))
                    .filter(|v| v.is_finite() && *v >= 0.),
                icon: Some(step_icon(shell.icon, &a)),
                title: Some(title.mount(div().min_w_0().truncate()).into_any_element()),
                subject: shell.subject.as_ref().map(|s| subject_element(s, &a)),
                metadata: shell
                    .metadata
                    .as_ref()
                    .and_then(|m| metadata_element(m, &a)),
            };
            v_flex()
                .id(SharedString::from(format!("tool-step-{key}")))
                .w_full()
                .min_w_0()
                .min_h(px(visuals::tools().step_line))
                .when(has_detail, |d| d.cursor(theme::clickable_cursor()))
                .child(render(&mut ui))
        } else if let Some(view) = template {
            v_flex()
                .id(SharedString::from(format!("tool-step-{key}")))
                .w_full()
                .min_w_0()
                .min_h(px(20.))
                .justify_center()
                .text_size(px(visuals::tools().step_font))
                .line_height(px(visuals::tools().step_line))
                .text_color(if shell.active() {
                    a.tool_active
                } else {
                    a.tool_step
                })
                .when(has_detail, |d| {
                    d.cursor(theme::clickable_cursor())
                        .hover(move |d| d.bg(a.row_hover))
                })
                .child(super::activity_template::header(
                    view,
                    shell,
                    part,
                    title,
                    disclosure.openness,
                    &a,
                ))
        } else if custom {
            let items = parts::children(root, |n| {
                Some(match n.slot {
                    Slot::ActivityIcon => parts::decorate(n, step_icon(shell.icon, &a)),
                    Slot::ActivityTitle => title
                        .mount(n.paint.apply(div().min_w_0().truncate(), true))
                        .into_any_element(),
                    Slot::ActivitySummary => {
                        if let Some(summary) = shell.summary.as_ref().filter(|s| !s.is_empty()) {
                            parts::label(n, summary.clone())
                        } else {
                            n.paint
                                .apply(div().min_w_0().overflow_hidden(), true)
                                .child(subject_element(shell.subject.as_ref()?, &a))
                                .into_any_element()
                        }
                    }
                    Slot::ActivityDuration => {
                        let duration = part
                            .duration_ms
                            .or_else(|| part.detail.view().finite("durationMs"))
                            .filter(|v| v.is_finite() && *v >= 0.)?;
                        parts::label(n, format_agent_duration(duration))
                    }
                    Slot::ActivityStatus if !shell.status.is_empty() => {
                        let label = match shell.status.as_str() {
                            "completed" => crate::localization::t("agent.status.completed"),
                            "failed" | "error" => crate::localization::t("agent.status.failed"),
                            _ if shell.active() => crate::localization::t("agent.status.running"),
                            other => other,
                        };
                        parts::label(n, label.to_owned())
                    }
                    Slot::Expand if has_detail => parts::decorate(
                        n,
                        Icon::new("chevron-right")
                            .with_size(px(14.))
                            .color(a.text_muted)
                            .rotate(disclosure.openness * std::f32::consts::FRAC_PI_2)
                            .into_any_element(),
                    ),
                    _ => return None,
                })
            });
            v_flex()
                .id(SharedString::from(format!("tool-step-{key}")))
                .w_full()
                .min_w_0()
                .gap(px(root.gap_px() as f32))
                .when(has_detail, |d| {
                    d.cursor(theme::clickable_cursor())
                        .hover(move |d| d.bg(a.row_hover))
                })
                .children(items)
        } else {
            step_line(
                StepLine {
                    id: SharedString::from(format!("tool-step-{key}")),
                    icon: step_icon(shell.icon, &a),
                    title,
                    subject: shell
                        .subject
                        .as_ref()
                        .map(|subject| subject_element(subject, &a)),
                    metadata: shell
                        .metadata
                        .as_ref()
                        .and_then(|metadata| metadata_element(metadata, &a)),
                    expandable: has_detail,
                    expanded: step_open,
                    disclosure,
                    active: shell.active(),
                    nested,
                },
                &a,
            )
        };
        let line = line.debug_selector({
            let selector = format!("agent-step:{part_id}");
            move || selector
        });
        let line = if has_detail {
            let (row, id) = (row_id.to_string(), part_id.clone());
            let default_expanded = shell.default_expanded;
            line.on_click(on_transcript_click(weak, move |s, _, _, cx| {
                let key = format!("{row}:{id}");
                {
                    let mut m = s.model.borrow_mut();
                    if m.group_selected.get(&row) == Some(&id) {
                        m.group_selected.remove(&row);
                        m.expanded.remove(&key);
                    } else if !m.expanded.remove(&key) {
                        m.expanded.insert(key.clone());
                    }
                    let now_open = m.expanded.contains(&key) != default_expanded;
                    let animate = !m.reduce_motion;
                    m.disclosures
                        .set_target(format!("tool-step:{key}"), &row, now_open, animate);
                }
                s.splice_row(&row, cx);
                cx.notify();
            }))
        } else {
            line
        };
        let weak_open = weak.clone();
        let open_file: OpenFile = Rc::new(move |path, _, cx| {
            let _ = weak_open.update(cx, |_, cx| cx.emit(TranscriptEvent::OpenFile(path)));
        });
        let viewed_strip = (!nested)
            .then(|| {
                let single = [Arc::new(part.clone())];
                render_viewed_images_strip(
                    &key,
                    &single,
                    self.input.workspace_root.as_deref(),
                    self.input.media_source.as_ref(),
                    Some(open_file.clone()),
                    palette,
                    &a,
                    window,
                    cx,
                )
            })
            .flatten();
        let copied_key = self
            .copied_part
            .as_ref()
            .filter(|(_, copied_row)| copied_row == row_id)
            .map(|(copied_key, _)| copied_key.clone());
        let detail = (has_detail && disclosure.visible(expanded)).then(|| match &shell.detail {
            ShellDetail::Command(cmd) => {
                let show_all = self.expanded_detail_outputs.contains(&key);
                let toggle_weak = weak.clone();
                let copy_weak = weak.clone();
                let copy_row = row_id.to_string();
                let (toggle_key, splice_row) = (key.clone(), row_id.to_string());
                let on_toggle_lines: ToggleLines = Rc::new(move |_, cx| {
                    let _ = toggle_weak.update(cx, |s, cx| {
                        {
                            let mut m = s.model.borrow_mut();
                            if !m.expanded_detail_outputs.remove(&toggle_key) {
                                m.expanded_detail_outputs.insert(toggle_key.clone());
                            }
                        }
                        s.splice_row(&splice_row, cx);
                        cx.notify();
                    });
                });
                let on_copy: CopyHandler = Rc::new(move |copied_id, _, cx| {
                    let _ = copy_weak.update(cx, |s, cx| {
                        s.mark_part_copied(copied_id, copy_row.clone(), cx);
                    });
                });
                command_card(
                    &key,
                    cmd,
                    show_all,
                    on_toggle_lines,
                    Some((self.selection.clone(), row_index, palette.selection)),
                    copied_key.as_deref(),
                    Some(on_copy),
                    &a,
                )
            }
            ShellDetail::Evidence(nodes) => {
                let toggle_weak = weak.clone();
                let copy_weak = weak.clone();
                let copy_row = row_id.to_string();
                let splice_row = row_id.to_string();
                let on_toggle_key: ToggleDetailKey = Rc::new(move |detail_key, _, cx| {
                    let _ = toggle_weak.update(cx, |s, cx| {
                        {
                            let mut m = s.model.borrow_mut();
                            if !m.expanded_detail_outputs.remove(&detail_key) {
                                m.expanded_detail_outputs.insert(detail_key);
                            }
                        }
                        s.splice_row(&splice_row, cx);
                        cx.notify();
                    });
                });
                let on_copy: CopyHandler = Rc::new(move |copied_id, _, cx| {
                    let _ = copy_weak.update(cx, |s, cx| {
                        s.mark_part_copied(copied_id, copy_row.clone(), cx);
                    });
                });
                let hint_path =
                    crate::features::chat_session::domain::activity_presentation::path_for_activity(
                        part,
                    );
                evidence_detail(
                    &key,
                    nodes,
                    (!hint_path.is_empty()).then_some(hint_path.as_str()),
                    Some(open_file),
                    &self.expanded_detail_outputs,
                    on_toggle_key,
                    Some((self.selection.clone(), row_index, palette.selection)),
                    copied_key.as_deref(),
                    Some(on_copy),
                    &a,
                )
            }
            ShellDetail::Prose { text, plan } => prose_branch(
                v_flex()
                    .gap(px(visuals::tools().step_gap))
                    .children(text.clone().map(|text| {
                        let size = visuals::tools().detail_font;
                        let line_height = visuals::tools().detail_line;
                        let lang = markdown::language(&text);
                        let font = Font {
                            family: theme::sans().into(),
                            fallbacks: Some(crate::ui::fonts::fallbacks_for(
                                crate::typography::fonts::Category::Sans,
                                Some(lang.as_ref()),
                            )),
                            ..Font::default()
                        };
                        let body: AnyElement = if text.is_empty() {
                            div().into_any_element()
                        } else {
                            RichText::plain(
                                SharedString::from(format!("{key}-prose-text")),
                                text,
                                font,
                                size,
                                line_height,
                                a.tool_subject,
                                WhiteSpace::Normal,
                            )
                            .with_host(self.selection.clone(), row_index)
                            .selection_color(palette.selection.into())
                            .into_any_element()
                        };
                        div()
                            .id(SharedString::from(format!("{key}-prose")))
                            .max_h(px(220.))
                            .overflow_y_scroll()
                            .whitespace_normal()
                            .child(body)
                    }))
                    .when(!plan.is_empty(), |d| d.child(plan_list(plan, &a)))
                    .into_any_element(),
                &a,
            )
            .into_any_element(),
        });
        let detail = detail.map(|detail| {
            let selector = format!("agent-step-detail:{part_id}");
            let wrapped = div()
                .debug_selector(move || selector)
                .child(detail)
                .into_any_element();
            disclosure_reveal(wrapped, disclosure, detail_height)
        });
        let frame = v_flex().min_w_0().when(!in_group, |d| {
            d.mx(px(visuals::tools().outer_margin))
                .mb(px(visuals::tools().step_bottom))
        });
        if let Some(view) = template {
            let body = (viewed_strip.is_some() || detail.is_some()).then(|| {
                v_flex()
                    .w_full()
                    .min_w_0()
                    .children(viewed_strip)
                    .children(detail)
                    .into_any_element()
            });
            return super::activity_template::with_body(view, frame, line, body);
        }
        if !custom {
            return frame
                .child(line)
                .children(viewed_strip)
                .children(detail)
                .into_any_element();
        }
        let content = (viewed_strip.is_some() || detail.is_some()).then(|| {
            let d = v_flex()
                .w_full()
                .min_w_0()
                .children(viewed_strip)
                .children(detail);
            d.when_some(root.find(Slot::ActivityBody), |d, n| {
                n.paint.apply(d, false)
            })
        });
        let frame = frame.gap(px(root.gap_px() as f32));
        if root
            .children
            .first()
            .is_some_and(|n| n.slot == Slot::ActivityBody)
        {
            frame.children(content).child(line).into_any_element()
        } else {
            frame.child(line).children(content).into_any_element()
        }
    }

    /// One stable disclosure per run. Status changes update its text and the
    /// live preview; only a user gesture opens the history.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_tool_group(
        &mut self,
        row_index: usize,
        row_id: &str,
        parts: &[Arc<Part>],
        weak: &WeakEntity<TranscriptView>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        if let Some(selected) = self.group_selected.get(row_id)
            && !parts.iter().any(|part| part.id == *selected)
        {
            self.group_selected.remove(row_id);
        }
        // Keep the normal expandable detail and navigation of each host step.
        let compact = self
            .skin
            .turn_style(po_ui_templates::ui::Kind::Activity)
            .is_some_and(|s| s.compact == Some(true));
        if compact
            || self
                .skin
                .layout(po_ui_templates::surface::Region::Activity)
                .metrics
                .show_steps
        {
            let mut rows = v_flex()
                .min_w_0()
                .when(compact, |d| d.border_t_1().border_color(a.border_subtle));
            for part in parts {
                rows = rows.child(
                    div()
                        .min_w_0()
                        .when(compact, |d| d.border_b_1().border_color(a.border_subtle))
                        .child(self.render_activity(
                            row_index, row_id, part, true, false, weak, window, cx,
                        )),
                );
            }
            return rows.into_any_element();
        }
        let group = v_flex().min_w_0().mx(px(visuals::tools().outer_margin));
        if let [part] = parts {
            return group
                .child(self.render_activity(row_index, row_id, part, true, false, weak, window, cx))
                .into_any_element();
        }

        let key = format!("{row_id}:work");
        let disclosure_key = format!("tool-fold:{key}");
        // A step picked inside the run (`group_selected`) opens it.
        let open = self.open_folds.contains(&key) || self.group_selected.contains_key(row_id);
        let disclosure = self.disclosures.frame(&disclosure_key, open);
        let fold_height = self.disclosures.height_slot(&disclosure_key);
        let (toggle, splice) = (key.clone(), row_id.to_string());
        let line = work_summary_line(
            format!("tool-work-{key}"),
            progress_summary(parts),
            disclosure,
            &a,
        )
        .debug_selector({
            let selector = format!("agent-work-fold:{row_id}");
            move || selector
        })
        .on_click(on_transcript_click(weak, move |s, _, _, cx| {
            s.toggle_tool_fold(&toggle, &splice, cx);
        }));
        let mut group = group.child(line);
        // While closing, keep the outgoing body as the only owner of its steps.
        // Mounting the preview too would duplicate live controls and image cards.
        if !disclosure.visible(open) {
            let preview = live_preview(parts);
            let hidden: Vec<_>;
            let strip_parts = if let Some(live) = preview {
                hidden = parts.iter().filter(|p| p.id != live.id).cloned().collect();
                hidden.as_slice()
            } else {
                parts
            };
            let weak_open = weak.clone();
            let open_file: OpenFile = Rc::new(move |path, _, cx| {
                let _ = weak_open.update(cx, |_, cx| cx.emit(TranscriptEvent::OpenFile(path)));
            });
            let strip = render_viewed_images_strip(
                &key,
                strip_parts,
                self.input.workspace_root.as_deref(),
                self.input.media_source.as_ref(),
                Some(open_file),
                palette,
                &a,
                window,
                cx,
            );
            if let Some(part) = preview {
                group = group.child(
                    self.render_activity(row_index, row_id, part, true, false, weak, window, cx),
                );
            }
            group = group.children(strip);
        } else {
            let mut body = v_flex().min_w_0().mt(px(visuals::spacing().micro));
            if single_bucket(parts) {
                for part in parts {
                    body =
                        body.child(self.render_activity(
                            row_index, row_id, part, true, false, weak, window, cx,
                        ));
                }
            } else {
                body = self.render_tool_segments(
                    body,
                    agent_tool_step_segments(parts),
                    row_index,
                    row_id,
                    weak,
                    window,
                    cx,
                );
            }
            group = group.child(disclosure_reveal(
                body.into_any_element(),
                disclosure,
                fold_height,
            ));
        }
        group.into_any_element()
    }

    /// A tool group's visible lines: each step, and each consecutive settled
    /// run of exploration or commands folded into its own summary row.
    #[allow(clippy::too_many_arguments)]
    fn render_tool_segments(
        &mut self,
        mut group: Div,
        segments: Vec<AgentToolStepSegment>,
        row_index: usize,
        row_id: &str,
        weak: &WeakEntity<TranscriptView>,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        for segment in segments {
            match segment {
                AgentToolStepSegment::Step { part, .. } => {
                    group =
                        group.child(self.render_activity(
                            row_index, row_id, &part, true, false, weak, window, cx,
                        ));
                }
                AgentToolStepSegment::Group {
                    id,
                    kind,
                    parts: folded,
                } => {
                    let key = format!("{row_id}:{id}");
                    let disclosure_key = format!("tool-fold:{key}");
                    let open = self.open_folds.contains(&key);
                    let disclosure = self.disclosures.frame(&disclosure_key, open);
                    let fold_height = self.disclosures.height_slot(&disclosure_key);
                    let (title, summary) = kind.title_and_summary();
                    let icon = match kind {
                        StepGroupKind::Explored { .. } => explore_icon(&a),
                        StepGroupKind::Commands { .. } => command_group_icon(&a),
                    };
                    let (toggle, splice) = (key.clone(), row_id.to_string());
                    let line = step_line(
                        StepLine {
                            id: SharedString::from(format!("tool-fold-{key}")),
                            icon,
                            title: StepTitle {
                                text: &title,
                                moving: None,
                            },
                            subject: (!summary.is_empty())
                                .then(|| subject_element(&StepSubject::Text(summary), &a)),
                            metadata: None,
                            expandable: true,
                            expanded: open,
                            disclosure,
                            active: false,
                            nested: false,
                        },
                        &a,
                    )
                    .debug_selector({
                        let selector = format!("agent-fold:{id}");
                        move || selector
                    })
                    .on_click(on_transcript_click(weak, move |s, _, _, cx| {
                        s.toggle_tool_fold(&toggle, &splice, cx);
                    }));
                    let weak_fold_open = weak.clone();
                    let fold_open_file: OpenFile = Rc::new(move |path, _, cx| {
                        let _ = weak_fold_open
                            .update(cx, |_, cx| cx.emit(TranscriptEvent::OpenFile(path)));
                    });
                    let fold_viewed_strip = render_viewed_images_strip(
                        &key,
                        &folded,
                        self.input.workspace_root.as_deref(),
                        self.input.media_source.as_ref(),
                        Some(fold_open_file),
                        palette,
                        &a,
                        window,
                        cx,
                    );
                    let mut fold = v_flex().min_w_0().child(line).children(fold_viewed_strip);
                    if disclosure.visible(open) {
                        let mut body = v_flex()
                            .min_w_0()
                            .ml(px(visuals::tools().group_indent))
                            .mt(px(visuals::spacing().micro))
                            .mb(px(visuals::spacing().inline));
                        for part in &folded {
                            body = body.child(self.render_activity(
                                row_index, row_id, part, true, true, weak, window, cx,
                            ));
                        }
                        fold = fold.child(disclosure_reveal(
                            body.into_any_element(),
                            disclosure,
                            fold_height,
                        ));
                    }
                    group = group.child(fold);
                }
            }
        }
        group
    }
}

impl TranscriptView {
    /// Opens or closes a folded run of steps (`open_folds`) and re-measures
    /// its row as it animates.
    fn toggle_tool_fold(&mut self, key: &str, row_id: &str, cx: &mut Context<Self>) {
        {
            let mut m = self.model.borrow_mut();
            let now_open = if m.open_folds.remove(key) {
                false
            } else {
                m.open_folds.insert(key.to_owned());
                true
            };
            let animate = !m.reduce_motion;
            m.disclosures
                .set_target(format!("tool-fold:{key}"), row_id, now_open, animate);
        }
        self.splice_row(row_id, cx);
        cx.notify();
    }
}
