use std::collections::{BTreeMap, HashSet};

use crate::i18n::wave_f1_text as copy;
use crate::timeline::model::{
    ApprovalTarget, RETENTION_SUMMARY_ROW_ID, RetentionPolicy, RowId, TimelineRow,
    TimelineRowTarget, TimelineSnapshot, ToolTarget, TurnPins, TurnSnapshot,
};

use super::schema::*;
use super::{FIXTURE_VERSION, MAX_PREVIEW_TARGET_TEXT_BYTES, MAX_PREVIEW_TOOL_LINES};

pub(super) fn build_snapshot(fixture: FixtureFile) -> Result<TimelineSnapshot, String> {
    if fixture.version != FIXTURE_VERSION {
        return Err(copy::preview::unsupported_version(fixture.version));
    }

    let mut turn_ids = HashSet::with_capacity(fixture.turns.len());
    let mut previous_first_row = None;
    let mut turns = Vec::with_capacity(fixture.turns.len());
    for turn in fixture.turns {
        if !turn_ids.insert(turn.id) {
            return Err(copy::preview::duplicate_turn(turn.id));
        }
        if turn.first_row >= fixture.rows.len() {
            return Err(copy::preview::turn_out_of_range(
                turn.id,
                turn.first_row,
                fixture.rows.len(),
            ));
        }
        if previous_first_row.is_some_and(|previous| turn.first_row <= previous) {
            return Err(copy::preview::TURNS_NOT_ASCENDING.to_owned());
        }
        previous_first_row = Some(turn.first_row);
        turns.push(
            TurnSnapshot::new(turn.id, turn.index, turn.prompt_preview, turn.first_row)
                .with_needs_input(turn.needs_input)
                .with_checkpoint(turn.checkpoint),
        );
    }

    for (label, pin) in [
        ("live_turn", fixture.pins.live_turn),
        ("selected_turn", fixture.pins.selected_turn),
    ] {
        if pin.is_some_and(|id| !turn_ids.contains(&id)) {
            return Err(copy::preview::pin_target_missing(label));
        }
    }

    let mut row_ids = HashSet::with_capacity(fixture.rows.len());
    let mut target_state = TargetValidationState::default();
    let mut targets: BTreeMap<RowId, TimelineRowTarget> = BTreeMap::new();
    let rows = fixture
        .rows
        .into_iter()
        .map(|row| {
            if row.id == RETENTION_SUMMARY_ROW_ID {
                return Err(format!(
                    "row {}: reserved retention summary row id is not allowed",
                    row.id
                ));
            }
            if !row_ids.insert(row.id) {
                return Err(copy::preview::duplicate_row(row.id));
            }
            if let Some(target) =
                build_row_target(row.id, row.kind, row.tool, row.approval, &mut target_state)?
            {
                targets.insert(row.id, target);
            }
            let mut timeline_row =
                TimelineRow::new(row.id, row.kind.into(), row.title, row.body_lines)
                    .expanded(row.expanded)
                    .with_tone(row.tone.into());
            if let Some(subtitle) = row.subtitle {
                timeline_row = timeline_row.with_subtitle(subtitle);
            }
            Ok(timeline_row)
        })
        .collect::<Result<Vec<_>, String>>()?;

    let policy = RetentionPolicy::default();
    let pins = TurnPins::new(fixture.pins.live_turn, fixture.pins.selected_turn);
    // 共享保留策略裁剪旧轮次/行时不会同步裁剪 `targets`；仅在存在类型化目标时做一次
    // 确定性只读预演，确保已被裁掉的行不再把 target 残留在最终快照中。
    if !targets.is_empty() {
        let preview_retained = TimelineSnapshot::new_with_retention(
            turns.clone(),
            rows.clone(),
            None,
            BTreeMap::new(),
            policy,
            pins,
        );
        let retained_row_ids: HashSet<RowId> =
            preview_retained.rows().iter().map(|row| row.id).collect();
        targets.retain(|row_id, _| retained_row_ids.contains(row_id));
    }

    Ok(TimelineSnapshot::new_with_retention(
        turns,
        rows,
        fixture.live_steps,
        targets,
        policy,
        pins,
    ))
}

#[derive(Default)]
struct TargetValidationState {
    approval_ids: HashSet<String>,
    target_text_bytes: usize,
    tool_line_count: usize,
}

fn build_row_target(
    row_id: RowId,
    kind: RowKindFixture,
    tool: Option<ToolPreviewFixture>,
    approval: Option<ApprovalPreviewFixture>,
    state: &mut TargetValidationState,
) -> Result<Option<TimelineRowTarget>, String> {
    match (tool, approval) {
        (None, None) => Ok(None),
        (Some(_), Some(_)) => Err(format!(
            "row {row_id}: cannot specify both tool and approval"
        )),
        (Some(tool), None) => {
            if !matches!(kind, RowKindFixture::ToolCard) {
                return Err(format!("row {row_id}: tool target requires kind tool_card"));
            }
            let has_code_surface = tool.pseudo_lines.iter().any(|line| !line.trim().is_empty())
                || tool
                    .preview_lines
                    .iter()
                    .any(|line| !line.trim().is_empty());
            if !has_code_surface {
                return Err(format!(
                    "row {row_id}: tool target requires non-empty pseudo_lines or preview_lines"
                ));
            }
            accumulate_tool_lines(
                &mut state.tool_line_count,
                tool.pseudo_lines.len(),
                MAX_PREVIEW_TOOL_LINES,
                row_id,
            )?;
            accumulate_tool_lines(
                &mut state.tool_line_count,
                tool.preview_lines.len(),
                MAX_PREVIEW_TOOL_LINES,
                row_id,
            )?;
            let bytes = checked_strings_bytes(
                [tool.intent.as_str(), tool.summary.as_str()]
                    .into_iter()
                    .chain(tool.pseudo_lines.iter().map(String::as_str))
                    .chain(tool.preview_lines.iter().map(String::as_str)),
                row_id,
                MAX_PREVIEW_TARGET_TEXT_BYTES,
            )?;
            accumulate_target_bytes(
                &mut state.target_text_bytes,
                bytes,
                MAX_PREVIEW_TARGET_TEXT_BYTES,
                row_id,
            )?;
            Ok(Some(TimelineRowTarget::Tool(ToolTarget {
                kind: tool.kind.into(),
                intent: tool.intent,
                pseudo_lines: tool.pseudo_lines,
                summary: tool.summary,
                preview_lines: tool.preview_lines,
                ..ToolTarget::default()
            })))
        }
        (None, Some(approval)) => {
            if !matches!(kind, RowKindFixture::ApprovalGate) {
                return Err(format!(
                    "row {row_id}: approval target requires kind approval_gate"
                ));
            }
            if !is_valid_preview_id(&approval.approval_id) {
                return Err(format!("row {row_id}: invalid approval_id"));
            }
            if !state.approval_ids.insert(approval.approval_id.clone()) {
                return Err(format!(
                    "row {row_id}: duplicate approval_id {}",
                    approval.approval_id
                ));
            }
            if approval.command.trim().is_empty() {
                return Err(format!("row {row_id}: approval command must not be empty"));
            }
            let bytes = checked_strings_bytes(
                [
                    approval.approval_id.as_str(),
                    approval.tool_label.as_str(),
                    approval.branch.as_str(),
                    approval.command.as_str(),
                    approval.warning.as_str(),
                    approval.source.as_str(),
                    approval.created_at.as_str(),
                ],
                row_id,
                MAX_PREVIEW_TARGET_TEXT_BYTES,
            )?;
            accumulate_target_bytes(
                &mut state.target_text_bytes,
                bytes,
                MAX_PREVIEW_TARGET_TEXT_BYTES,
                row_id,
            )?;
            Ok(Some(TimelineRowTarget::Approval(ApprovalTarget {
                approval_id: approval.approval_id,
                tool_label: approval.tool_label,
                branch: approval.branch,
                command: approval.command,
                warning: approval.warning,
                source: approval.source,
                created_at: approval.created_at,
                high_risk: false,
                allow_session_permitted: false,
                audit: None,
            })))
        }
    }
}

pub(super) fn accumulate_tool_lines(
    total: &mut usize,
    additional: usize,
    limit: usize,
    row_id: RowId,
) -> Result<(), String> {
    let next = total
        .checked_add(additional)
        .ok_or_else(|| format!("row {row_id}: preview tool line count overflow (limit {limit})"))?;
    if next > limit {
        return Err(format!(
            "row {row_id}: preview tool line count exceeds limit ({next} > {limit})"
        ));
    }
    *total = next;
    Ok(())
}

pub(super) fn accumulate_target_bytes(
    total: &mut usize,
    additional: usize,
    limit: usize,
    row_id: RowId,
) -> Result<(), String> {
    let next = total.checked_add(additional).ok_or_else(|| {
        format!("row {row_id}: preview target text budget overflow (limit {limit} bytes)")
    })?;
    if next > limit {
        return Err(format!(
            "row {row_id}: preview target text exceeds budget ({next} > {limit} bytes)"
        ));
    }
    *total = next;
    Ok(())
}

fn checked_strings_bytes<'a, I>(strings: I, row_id: RowId, limit: usize) -> Result<usize, String>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut sum = 0usize;
    for text in strings {
        accumulate_target_bytes(&mut sum, text.len(), limit, row_id)?;
    }
    Ok(sum)
}

fn is_valid_preview_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
