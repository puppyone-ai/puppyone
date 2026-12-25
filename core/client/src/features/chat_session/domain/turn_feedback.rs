//! Progress and execution are different facts. A turn may write a message,
//! call another tool and only then receive its authoritative terminal event.
use crate::agent::contract::dto::AgentProjection;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnFeedback<'a> {
    Idle,
    Waiting,
    Thinking,
    Working,
    Streaming(&'a str),
    Answered,
    Attention,
}

/// All consumers use the current turn only. The durable feed can give every
/// assistant fragment the same revision: transcript order breaks those ties.
pub fn turn_feedback(projection: &AgentProjection) -> TurnFeedback<'_> {
    use TurnFeedback::*;
    let Some(turn) = projection.running_turn() else {
        return Idle;
    };
    if projection
        .approvals
        .iter()
        .any(|a| a.turn_id.is_empty() || a.turn_id == turn)
        || projection
            .questions
            .iter()
            .any(|q| q.turn_id.is_empty() || q.turn_id == turn)
    {
        return Waiting;
    }
    let activity = |kind: &str, status: &str| match kind {
        "user" | "usage" | "permission" | "question" | "notification" | "system" => None,
        "error" | "warning" => Some(Attention),
        "reasoning"
            if matches!(
                status,
                "completed" | "cancelled" | "interrupted" | "unknown"
            ) =>
        {
            None
        }
        "reasoning"
            if matches!(
                status,
                "running" | "pending" | "in-progress" | "waiting-for-user" | "blocked"
            ) =>
        {
            Some(Thinking)
        }
        _ => Some(Working),
    };
    let reply = |id, text: &str, streaming| {
        (!text.trim().is_empty()).then_some(if streaming { Streaming(id) } else { Answered })
    };
    if !projection.parts.is_empty() {
        return projection
            .parts
            .iter()
            .filter(|p| p.turn_id.as_deref() == Some(turn))
            .filter_map(|p| {
                let phase = if p.kind == "assistant" {
                    reply(p.id.as_str(), &p.text, p.streaming)
                } else {
                    activity(&p.kind, &p.status)
                }?;
                Some((
                    (p.updated_sequence.unwrap_or(p.sequence), p.sequence),
                    phase,
                ))
            })
            .max_by_key(|(order, _)| *order)
            .map_or(Thinking, |(_, phase)| phase);
    }
    // The machine feed has separate message and activity collections. Its
    // sequence is display order, while updatedSequence is a transport cursor.
    let messages = projection
        .messages
        .iter()
        .filter(|m| m.turn_id.as_deref() == Some(turn) && m.role == "assistant")
        .filter_map(|m| Some((m.sequence, reply(m.id.as_str(), &m.text, m.streaming)?)));
    let steps = projection
        .activities
        .iter()
        .filter(|a| a.turn_id.as_deref() == Some(turn))
        .filter_map(|a| Some((a.sequence, activity(&a.kind, &a.status)?)));
    messages
        .chain(steps)
        .max_by_key(|(sequence, _)| *sequence)
        .map_or(Thinking, |(_, phase)| phase)
}
