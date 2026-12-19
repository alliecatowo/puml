//! Multi-block `@start<kind> ... @end<kind>` source splitter for `puml-wasm`.
//!
//! Mirrors the CLI multi-block splitting rules in `src/cli_run/input.rs` while
//! retaining exact byte offsets into the caller's original source buffer so
//! diagnostics remap to the original line and column.

use puml::source::Span;
use puml::{Diagnostic, FrontendSelection};

/// A slice of a single diagram block together with its starting byte offset in
/// the original input string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BlockSlice<'a> {
    pub(crate) source: &'a str,
    pub(crate) offset: usize,
}

/// Diagram kinds that can appear as `@start<kind>` ... `@end<kind>` blocks.
const BLOCK_KINDS: &[&str] = &[
    "uml",
    "mindmap",
    "wbs",
    "gantt",
    "json",
    "yaml",
    "salt",
    "ditaa",
    "regex",
    "ebnf",
    "math",
    "latex",
    "wire",
    "sdl",
    "nwdiag",
    "files",
    "chronology",
    "chen",
    "chart",
    "board",
    "archimate",
    "picouml",
];

/// Split `source` into one or more diagram block slices matching CLI semantics.
///
/// - Mermaid inputs and headerless/empty inputs return a single slice covering
///   the original source (preserving offsets and downstream error behavior).
/// - Inputs containing `@start<kind>` markers are split into separate blocks
///   with exact byte offsets; unmatched boundaries return a diagnostic with a
///   span pointing at the offending line.
pub(crate) fn split_blocks_for_frontend(
    source: &str,
    frontend: FrontendSelection,
) -> Result<Vec<BlockSlice<'_>>, Diagnostic> {
    let (body, base_offset) = match source.strip_prefix('\u{feff}') {
        Some(rest) => (rest, '\u{feff}'.len_utf8()),
        None => (source, 0),
    };

    if matches!(frontend, FrontendSelection::Mermaid) || body.trim().is_empty() {
        return Ok(vec![BlockSlice {
            source: body,
            offset: base_offset,
        }]);
    }

    let has_start_marker = body
        .lines()
        .any(|line| start_marker_kind(strip_inline_plantuml_comment(line).trim()).is_some());
    if !has_start_marker {
        return Ok(vec![BlockSlice {
            source: body,
            offset: base_offset,
        }]);
    }

    let mut blocks = Vec::new();
    // (kind, 1-based start line, byte start offset in `body`)
    let mut open: Option<(&'static str, usize, usize)> = None;
    let mut offset = 0usize;

    for (line_idx, raw_line) in body.split_inclusive('\n').enumerate() {
        let line_start = offset;
        offset += raw_line.len();
        let line_content = raw_line.trim_end_matches(['\r', '\n']);
        let line_span = Span::new(
            base_offset + line_start,
            base_offset + line_start + line_content.len(),
        );
        let marker = strip_inline_plantuml_comment(line_content).trim();

        if let Some(kind) = start_marker_kind(marker) {
            if let Some((open_kind, open_line, _)) = open {
                return Err(Diagnostic::error(format!(
                    "unmatched @start{open_kind}/@end{open_kind} boundary: found @start{kind} at line {} before closing previous block started at line {open_line}",
                    line_idx + 1,
                ))
                .with_span(line_span));
            }
            open = Some((kind, line_idx + 1, line_start));
        } else if open.is_none() {
            if let Some(kind) = end_marker_kind(marker) {
                return Err(Diagnostic::error(format!(
                    "unmatched @start{kind}/@end{kind} boundary: found @end{kind} at line {} without a preceding @start{kind}",
                    line_idx + 1,
                ))
                .with_span(line_span));
            }
        }

        if let Some((_, _, block_start)) = open {
            // Any end marker closes the block; a start/end kind mismatch is
            // diagnosed downstream (e.g. E_BLOCK_MISMATCH or E_PICOUML_MARKER_MIXED).
            if end_marker_kind(marker).is_some() {
                let block_end = line_start + line_content.len();
                blocks.push(BlockSlice {
                    source: &body[block_start..block_end],
                    offset: base_offset + block_start,
                });
                open = None;
            }
        }
    }

    if let Some((kind, line, block_start)) = open {
        let start_line_len = body[block_start..]
            .split('\n')
            .next()
            .unwrap_or_default()
            .trim_end_matches('\r')
            .len();
        return Err(Diagnostic::error(format!(
            "unmatched @start{kind}/@end{kind} boundary: @start{kind} at line {line} is missing a closing @end{kind}"
        ))
        .with_span(Span::new(
            base_offset + block_start,
            base_offset + block_start + start_line_len,
        )));
    }

    if blocks.is_empty() {
        Ok(vec![BlockSlice {
            source: body,
            offset: base_offset,
        }])
    } else {
        Ok(blocks)
    }
}

/// Shift a block-local diagnostic span back into the full source coordinates.
pub(crate) fn shift_diagnostic_span(mut diag: Diagnostic, offset: usize) -> Diagnostic {
    if offset == 0 {
        return diag;
    }
    if let Some(span) = diag.span {
        diag.span = Some(Span::new(span.start + offset, span.end + offset));
    }
    diag
}

fn strip_inline_plantuml_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (idx, ch) in line.char_indices() {
        if ch == '"' {
            in_quotes = !in_quotes;
            continue;
        }
        if ch == '\'' && !in_quotes {
            return &line[..idx];
        }
    }
    line
}

fn matches_uml_marker(line: &str, prefix: &str, kind: &str) -> bool {
    let marker_len = prefix.len() + kind.len();
    let Some(head) = line.get(..marker_len) else {
        return false;
    };
    if !head[..prefix.len()].eq_ignore_ascii_case(prefix)
        || !head[prefix.len()..].eq_ignore_ascii_case(kind)
    {
        return false;
    }
    let rest = &line[marker_len..];
    rest.is_empty() || rest.starts_with(char::is_whitespace)
}

fn start_marker_kind(marker: &str) -> Option<&'static str> {
    BLOCK_KINDS
        .iter()
        .copied()
        .find(|kind| matches_uml_marker(marker, "@start", kind))
}

fn end_marker_kind(marker: &str) -> Option<&'static str> {
    BLOCK_KINDS
        .iter()
        .copied()
        .find(|kind| matches_uml_marker(marker, "@end", kind))
}
