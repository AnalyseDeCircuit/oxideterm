use super::*;
use std::collections::{HashMap, HashSet};

use oxideterm_terminal_engine::{grid::Grid, index::Column, screen::cell::Cell};

#[derive(Clone, Copy, Debug)]
pub(super) struct TextAnchor {
    head: usize,
    offset: usize,
    after_line: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct CommandAnchors {
    start: Option<TextAnchor>,
    command: Option<TextAnchor>,
    output_start: Option<TextAnchor>,
    pub(super) output_end: Option<TextAnchor>,
}

impl CommandAnchors {
    pub(super) fn capture(grid: &Grid<Cell>, mark: &TerminalCommandMark) -> Self {
        let at = |line| anchor(grid, TerminalCommandPosition { line, column: 0 }, false);
        Self {
            start: at(mark.start_line),
            command: at(mark.command_line),
            output_start: mark
                .output_start
                .and_then(|point| anchor(grid, point, true)),
            output_end: None,
        }
    }

    fn heads(&self) -> impl Iterator<Item = usize> {
        [self.start, self.command, self.output_start, self.output_end]
            .into_iter()
            .flatten()
            .map(|point| point.head)
    }
}

#[derive(Default)]
pub(super) struct ShellReflow {
    resize_generation: u64,
    host_clear_generation: u64,
    commands: HashMap<String, CommandAnchors>,
    prompt: Option<TextAnchor>,
    input: Option<TextAnchor>,
    fragment: Option<TextAnchor>,
    excluded: Vec<(TextAnchor, TextAnchor)>,
}

impl ShellReflow {
    pub(super) fn clear_anchors(&mut self) {
        self.commands.clear();
        self.prompt = None;
        self.input = None;
        self.fragment = None;
        self.excluded.clear();
    }

    pub(super) fn forget(&mut self, id: &str) {
        self.commands.remove(id);
    }
}

fn row_width(grid: &Grid<Cell>, row: Line) -> usize {
    let columns = grid.columns();
    columns
        - usize::from(
            grid[row]
                .cell(Column(columns - 1))
                .flags
                .contains(Flags::LEADING_WIDE_CHAR_SPACER),
        )
}

pub(super) fn wraps(grid: &Grid<Cell>, row: Line) -> bool {
    grid[row]
        .cell(Column(grid.columns() - 1))
        .flags
        .contains(Flags::WRAPLINE)
}

pub(super) fn anchor(
    grid: &Grid<Cell>,
    position: TerminalCommandPosition,
    boundary: bool,
) -> Option<TextAnchor> {
    if position.line > grid.total_lines() {
        return None;
    }
    let mut line = position.line;
    let mut after_line = false;
    // A newline boundary belongs to the completed text, not to the next prompt,
    // whose row can be erased and redrawn by the shell's line editor.
    if boundary
        && position.column == 0
        && line > 0
        && !wraps(grid, Line(line as i32 - grid.history_size() as i32 - 1))
    {
        line -= 1;
        after_line = true;
    }
    if line >= grid.total_lines() {
        return None;
    }
    let mut row = Line(line as i32 - grid.history_size() as i32);
    let mut offset = position.column.min(row_width(grid, row));
    while row > grid.topmost_line() && wraps(grid, row - 1) {
        row -= 1;
        offset += row_width(grid, row);
    }
    Some(TextAnchor {
        head: grid[row].identity(),
        offset,
        after_line,
    })
}

// Row identities survive movement; the first row of a logical line survives
// both merging and splitting. Count cell columns, excluding wide-glyph padding.
type LogicalLines = HashMap<usize, Vec<(usize, usize)>>;

fn index_lines(grid: &Grid<Cell>, wanted: &HashSet<usize>) -> LogicalLines {
    let mut lines = HashMap::new();
    if wanted.is_empty() {
        return lines;
    }
    let mut ids = wanted.iter().copied().collect::<Vec<_>>();
    grid.visit_logical_heads(&mut ids, |head, mut row| {
        let spans = lines.entry(head).or_insert_with(Vec::new);
        loop {
            let line = (row.0 + grid.history_size() as i32) as usize;
            spans.push((line, row_width(grid, row)));
            if row == grid.bottommost_line() || !wraps(grid, row) {
                break;
            }
            row += 1;
        }
    });
    lines
}

fn resolve(lines: &LogicalLines, anchor: Option<TextAnchor>) -> Option<TerminalCommandPosition> {
    let anchor = anchor?;
    let rows = lines.get(&anchor.head)?;
    if anchor.after_line {
        return Some(TerminalCommandPosition {
            line: rows.last()?.0 + 1,
            column: 0,
        });
    }
    let mut offset = anchor.offset;
    for (index, &(line, width)) in rows.iter().enumerate() {
        if offset < width || (offset == width && index + 1 == rows.len()) {
            return Some(TerminalCommandPosition {
                line,
                column: offset,
            });
        }
        offset = offset.checked_sub(width)?;
    }
    None
}

// These anchors belong to pane-local marks. The parser must never publish
// a shell event or a command fact for an inferred submission.
pub(crate) fn reflow_inferred<T: EventListener>(
    term: &Term<T>,
    marks: &mut Vec<TerminalCommandMark>,
) {
    let wanted = marks
        .iter()
        .filter_map(|m| m.grid.as_ref()?.inferred.as_ref())
        .flat_map(|r| r.anchors.heads())
        .collect();
    let lines = index_lines(term.primary_grid(), &wanted);
    let stamp = CommandGrid::capture(term);
    marks.retain_mut(|mark| {
        let Some(grid) = &mut mark.grid else {
            return true;
        };
        let Some(range) = &grid.inferred else {
            return true;
        };
        let anchors = range.anchors;
        let Some(command) = resolve(&lines, anchors.command) else {
            return false;
        };
        // Logical heads survive a partial erase. Resize discards the old
        // prefix coordinates, so a newer clear stamp cannot certify them.
        if grid.identity != stamp.identity
            || grid.cleared != stamp.cleared
            || mark.command_line_clipped
        {
            return false;
        }
        *grid = CommandGrid {
            inferred: grid.inferred.take(),
            ..stamp.clone()
        };
        mark.start_line = resolve(&lines, anchors.start).unwrap_or(command).line;
        mark.command_line = command.line;
        mark.output_start = resolve(&lines, anchors.output_start);
        mark.output_end = resolve(&lines, anchors.output_end);
        if mark.output_start.is_none() || (mark.is_closed && mark.output_end < mark.output_start) {
            mark.output_confidence = TerminalCommandMarkConfidence::Unknown;
            mark.output_end = None;
            mark.end_line = Some(command.line);
        } else {
            mark.end_line = mark
                .output_end
                .map(|p| p.line.saturating_sub(1).max(command.line));
        }
        true
    });
}

impl TerminalShellIntegration {
    pub(crate) fn after_transport_restart<T: EventListener>(term: &Term<T>) -> Self {
        // SSH retains the grid across transports. Prior clears belong to the old parser.
        let mut shell = Self::default();
        shell.reflow.host_clear_generation = term.host_clear_generation();
        shell
    }

    pub(super) fn capture_prompt_anchors<T: EventListener>(&mut self, term: &Term<T>) {
        let grid = term.primary_grid();
        self.reflow.prompt = self
            .state
            .prompt_start
            .and_then(|point| anchor(grid, point, false));
        self.reflow.input = self
            .state
            .command_start
            .and_then(|point| anchor(grid, point, false));
        self.reflow.fragment = self
            .state
            .prompt_fragment
            .and_then(|point| anchor(grid, point, false));
        self.reflow.excluded.clear();
        self.reflow
            .excluded
            .extend(self.state.excluded.iter().filter_map(|&(start, end)| {
                Some((anchor(grid, start, false)?, anchor(grid, end, false)?))
            }));
    }

    pub(super) fn capture_command_anchors<T: EventListener>(
        &mut self,
        term: &Term<T>,
        events: &[TerminalCommandMarkEvent],
    ) {
        let grid = term.primary_grid();
        for event in events {
            let mark = match event {
                TerminalCommandMarkEvent::Bookmark(mark)
                | TerminalCommandMarkEvent::Created(mark)
                | TerminalCommandMarkEvent::Closed(mark)
                    if !mark.detached_from_grid() =>
                {
                    mark
                }
                _ => continue,
            };
            let anchors = self
                .reflow
                .commands
                .entry(mark.command_id.clone())
                .or_insert_with(|| CommandAnchors::capture(grid, mark));
            anchors.output_end = mark.output_end.and_then(|point| anchor(grid, point, true));
        }
    }

    pub(crate) fn reflow_command_marks<T: EventListener>(
        &mut self,
        term: &Term<T>,
        mut emit: impl FnMut(crate::TerminalEvent),
    ) {
        let resized = self.reflow.resize_generation != term.resize_generation();
        let clears = term
            .host_clear_generation()
            .wrapping_sub(self.reflow.host_clear_generation);
        if !resized && clears == 0 {
            return;
        }
        self.reflow.resize_generation = term.resize_generation();
        if clears != 0 {
            // A host clear removes visual ranges, but the shell still owes D
            // for the running command. Keep its identity and timing off-grid.
            self.reflow.host_clear_generation = term.host_clear_generation();
            self.reflow.commands.clear();
            self.marks.retain_mut(|mark| {
                if mark.is_closed {
                    return false;
                }
                mark.grid = None;
                mark.output_start = None;
                mark.stale = true;
                true
            });
        }
        let mut wanted = HashSet::new();
        for anchors in self.reflow.commands.values() {
            wanted.extend(anchors.heads());
        }
        wanted.extend(
            [self.reflow.prompt, self.reflow.input, self.reflow.fragment]
                .into_iter()
                .flatten()
                .map(|anchor| anchor.head),
        );
        let grid = term.primary_grid();
        for (start, end) in &self.reflow.excluded {
            wanted.extend([start.head, end.head]);
        }
        let lines = index_lines(grid, &wanted);
        let origin = std::mem::take(&mut self.mark_origin);
        let stamp = CommandGrid::capture(term);
        self.marks.retain_mut(|mark| {
            if mark.trim_history(origin) {
                return true;
            }
            self.reflow.forget(&mark.command_id);
            false
        });
        for mark in &mut self.marks {
            if mark.detached_from_grid() {
                continue;
            }
            let mut grid = stamp.clone();
            if !mark.is_closed {
                grid.running = self
                    .state
                    .active_command_id
                    .as_ref()
                    .map(std::sync::Arc::downgrade);
            }
            mark.grid = Some(grid);
            let Some(anchors) = self.reflow.commands.get(&mark.command_id) else {
                continue;
            };
            let start = resolve(&lines, anchors.start);
            let command = resolve(&lines, anchors.command);
            // A clipped prefix has no surviving logical head. Its retained
            // output starts at the history boundary, not at a new prompt.
            let clipped_prefix = mark.command_line_clipped
                && mark.output_start == Some(TerminalCommandPosition::default());
            mark.output_start = resolve(&lines, anchors.output_start)
                .or_else(|| clipped_prefix.then(TerminalCommandPosition::default));
            mark.output_end = resolve(&lines, anchors.output_end);
            if mark.output_start.is_none() {
                mark.stale = true;
                mark.output_confidence = TerminalCommandMarkConfidence::Unknown;
            }
            if let Some(command) = command {
                mark.start_line = start.map_or(command.line, |start| start.line);
                mark.command_line = command.line;
            } else {
                mark.start_line = 0;
                mark.command_line = 0;
                mark.command_line_clipped = true;
            }
            if let Some(end) = mark.output_end {
                if mark.output_start.is_some_and(|begin| end < begin) {
                    mark.stale = true;
                    mark.output_confidence = TerminalCommandMarkConfidence::Unknown;
                }
                mark.end_line = Some(
                    end.line
                        .saturating_sub(usize::from(end.column == 0))
                        .max(mark.start_line),
                );
            } else if mark.is_closed {
                mark.stale = true;
                mark.output_confidence = TerminalCommandMarkConfidence::Unknown;
            }
        }
        self.state.prompt_start = resolve(&lines, self.reflow.prompt);
        self.state.command_start = resolve(&lines, self.reflow.input);
        self.state.prompt_fragment = resolve(&lines, self.reflow.fragment);
        self.state.excluded.clear();
        self.state
            .excluded
            .extend(self.reflow.excluded.iter().filter_map(|&(start, end)| {
                let start = resolve(&lines, Some(start))?;
                let end = resolve(&lines, Some(end))?;
                (start < end).then_some((start, end))
            }));
        self.state.active_start_line = self.state.active_command_id.as_ref().and_then(|id| {
            self.marks
                .iter()
                .find(|mark| mark.command_id == id.as_ref() && !mark.stale)
                .map(|mark| mark.start_line)
        });
        if clears != 0 {
            if self.state.prompt_fragment.is_none() {
                self.state.secondary_prompt = false;
            }
            if self.state.active_command_id.is_none()
                && self.state.prompt_start.is_none()
                && self.state.command_start.is_none()
            {
                self.state.lifecycle = ShellIntegrationLifecycleState::Closed;
                self.state.pending_command_text = None;
                self.state.pending_command_text_from_protocol = false;
            }
            // A full reflow would retire pane submissions made after the clear.
            emit(crate::TerminalEvent::CommandMark(
                TerminalCommandMarkEvent::HostCleared {
                    count: clears,
                    cols: grid.columns(),
                    rows: grid.screen_lines(),
                    prompt_start: self.state.prompt_start,
                    input_start: self.state.command_start,
                },
            ));
            return;
        }
        emit(crate::TerminalEvent::CommandMark(
            TerminalCommandMarkEvent::Reflowed {
                cols: grid.columns(),
                rows: grid.screen_lines(),
                prompt_start: self.state.prompt_start,
                input_start: self.state.command_start,
                marks: self.command_marks(),
            },
        ));
    }
}
