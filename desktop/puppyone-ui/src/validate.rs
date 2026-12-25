use super::*;
#[derive(Clone, Copy, PartialEq)]
enum Area {
    Root,
    Chat,
    Turn,
    Step,
}
#[derive(Clone, Copy, PartialEq)]
enum Pointer {
    Free,
    Action,
    WindowDrag,
}

impl Scene {
    /// Validate in the desktop even when the worker has already checked the frame.
    pub fn validate(&self, data: &Input) -> Result<(), String> {
        self.validate_with_panels(data, |_| true)
    }

    /// Check references against the same appearance that produced this frame.
    pub fn validate_with_panels(
        &self,
        data: &Input,
        declared: impl Fn(&str) -> bool,
    ) -> Result<(), String> {
        let mut count = 0;
        for (area, root) in [
            (Area::Root, &self.root),
            (Area::Chat, &self.chat),
            (Area::Turn, &self.turn),
        ] {
            let mut slots = vec![];
            check(root, area, data, 0, &mut count, &mut slots, Pointer::Free)?;
            for slot in &slots {
                if let Kind::Panel(name) = slot
                    && !declared(name)
                {
                    return Err(format!("undeclared window panel {name:?}"));
                }
            }
            let required: &[Kind] = match area {
                Area::Root | Area::Step => &[],
                Area::Chat => &[Kind::TaskBar, Kind::Status, Kind::Stream, Kind::Composer],
                Area::Turn => &[Kind::User, Kind::Activity, Kind::Assistant],
            };
            if required.iter().any(|slot| !slots.contains(slot)) {
                return Err("missing native interaction region".into());
            }
        }
        Ok(())
    }
}
pub(super) fn validate_activity(view: &View, timeline: bool, step: bool) -> Result<usize, String> {
    use ActivityPart::*;
    let mut count = 0;
    let mut slots = vec![];
    check(
        view,
        Area::Step,
        &Input::default(),
        0,
        &mut count,
        &mut slots,
        Pointer::Free,
    )?;
    let has = |p| slots.contains(&Kind::ActivityPart(p));
    if count > 48 || (!has(Title) && !has(Summary)) {
        return Err("activity needs a title or summary and at most 48 nodes".into());
    }
    if timeline
        && slots
            .iter()
            .any(|slot| !matches!(slot, Kind::ActivityPart(Title | Ribbon)))
    {
        return Err("timeline accepts only title and ribbon mounts".into());
    }
    if step && has(Ribbon) {
        return Err("ribbon requires ActivityKind::Timeline".into());
    }
    if has(Body)
        && (view.kind != Kind::Column
            || ![view.children.first(), view.children.last()]
                .into_iter()
                .flatten()
                .any(|v| v.kind == Kind::ActivityPart(Body)))
    {
        return Err("body must be the first or last child of the activity column".into());
    }
    Ok(count)
}

fn check(
    node: &View,
    area: Area,
    data: &Input,
    depth: usize,
    count: &mut usize,
    slots: &mut Vec<Kind>,
    parent: Pointer,
) -> Result<(), String> {
    use Kind::*;
    *count += 1;
    if *count > 2048 || depth > 20 || (area == Area::Step && (*count > 48 || depth > 8)) {
        return Err("template exceeds layout budget".into());
    }
    let s = &node.style;
    if [s.w, s.h, s.max_w]
        .into_iter()
        .flatten()
        .any(|v| !(0.0..=8192.).contains(&v))
        || s.font.is_some_and(|v| !(7.0..=144.).contains(&v))
        || [s.gap, s.pad, s.mb]
            .into_iter()
            .chain(s.corners)
            .any(|v| !(0.0..=512.).contains(&v))
        || s.gutter.is_some_and(|v| !(0.0..=120.).contains(&v))
        || s.shadow.is_some_and(|Shadow(x, y, b, _)| {
            !(-128.0..=128.).contains(&x)
                || !(-128.0..=128.).contains(&y)
                || !(0.0..=96.).contains(&b)
        })
        || s.lines.is_some_and(|n| !(1..=8).contains(&n))
        || s.padding
            .is_some_and(|e| e.iter().any(|v| !(0.0..=512.).contains(v)))
        || s.outline.is_some_and(|(w, _)| !(0.0..=16.).contains(&w))
        || s.line.is_some_and(|v| !(6.0..=192.).contains(&v))
        || s.weight.is_some_and(|w| !(100..=900).contains(&w))
        || s.family
            .as_ref()
            .is_some_and(|f| f.is_empty() || f.len() > 96 || f.chars().any(char::is_control))
        || (s.backdrop == Some(true)
            && (!matches!(node.kind, Polyline { .. }) || node.action.is_some() || depth == 0))
        || (s.compact == Some(true)
            && !matches!(node.kind, Workbench | Composer | Stream | Activity | User))
        || (s.lanes.is_some() && node.kind != Kind::ActivityPart(crate::ActivityPart::Ribbon))
        || (s.gradient.is_some() && s.bg.is_none())
        || (s.resizable && !matches!(node.kind, Sidebar | Drawer | Panel(_)))
    {
        return Err("invalid visual property".into());
    }
    if let Some(Action::OpenChat(id)) = node.action
        && (area != Area::Root
            || parent != Pointer::Free
            || !data.sessions.iter().any(|s| s.id == id))
    {
        return Err("action is outside this view".into());
    }
    if let Some(Action::Toggle(id) | Action::WindowToggle(id)) = node.action
        && (area != Area::Root || parent != Pointer::Free || id >= 64)
    {
        return Err("invalid local action".into());
    }
    if s.scroll
        && (!matches!(node.kind, Kind::Column | Kind::Row)
            || node.action.is_some()
            || area != Area::Root)
    {
        return Err("scrolling requires a root container".into());
    }
    let pointer = if s.window_drag == Some(true) {
        if area != Area::Root
            || parent != Pointer::Free
            || node.action.is_some()
            || !matches!(node.kind, Row | Column)
        {
            return Err("window drag requires a passive root container".into());
        }
        Pointer::WindowDrag
    } else if node.action.is_some() {
        Pointer::Action
    } else {
        parent
    };
    if pointer == Pointer::WindowDrag && s.scroll {
        return Err("a window drag region cannot scroll".into());
    }
    if !node.children.is_empty() && !matches!(node.kind, Column | Row) {
        return Err("only containers can have children".into());
    }
    match &node.kind {
        Column | Row => {}
        ComputerName if area == Area::Root => {}
        SessionIcon(id) | SessionAge(id) | SessionAgent(id)
            if area == Area::Root && data.sessions.iter().any(|s| s.id == *id) => {}
        Polyline { points, stroke, .. } => {
            if !(2..=256).contains(&points.len())
                || !(0.5..=16.).contains(stroke)
                || points.iter().flatten().any(|p| !(0.0..=1.0).contains(p))
            {
                return Err("invalid path geometry".into());
            }
            *count += points.len();
            if *count > 2048 {
                return Err("path exceeds layout budget".into());
            }
        }
        Text(v) => {
            if v.len() > 4096 {
                return Err("label is too long".into());
            }
        }
        slot => {
            let valid = match slot {
                Sidebar => area == Area::Root && data.sidebar,
                Workbench => area == Area::Root,
                Panel(id) => area == Area::Root && crate::valid_id(id),
                Drawer => area == Area::Root && data.drawer,
                Chat(id) => area == Area::Root && Some(*id) == data.active,
                TaskBar | Status | Stream | Composer => area == Area::Chat,
                Activity | User | Assistant => area == Area::Turn,
                ActivityPart(_) => area == Area::Step,
                _ => false,
            };
            let mount = if matches!(slot, Chat(_)) {
                Workbench
            } else {
                slot.clone()
            };
            if !valid || pointer != Pointer::Free || slots.contains(&mount) {
                return Err(format!("invalid or duplicate native mount {slot:?}"));
            }
            slots.push(mount);
        }
    }
    for child in &node.children {
        check(child, area, data, depth + 1, count, slots, pointer)?;
    }
    Ok(())
}
