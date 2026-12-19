//! Start-tag detection and single-block extraction for specialized families.

use std::borrow::Cow;

use super::SpecializedFamily;
use crate::diagnostic::Diagnostic;
use crate::source::Span;

const BLOCK_MARKER_KINDS: &[&str] = &[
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

pub(super) fn detect_specialized_start(source: &str) -> Option<(SpecializedFamily, usize)> {
    let start_offset = skip_outside_trivia(source, 0);
    if start_offset >= source.len() {
        return None;
    }
    let (line_end, _) = current_line_bounds(source, start_offset);
    let (_, _, first_line) = trimmed_line_slice(source, start_offset, line_end);
    let family = SpecializedFamily::ALL
        .into_iter()
        .find(|family| matches_marker(first_line, family.start_tag()))?;
    Some((family, start_offset))
}

fn skip_outside_trivia(source: &str, mut offset: usize) -> usize {
    if offset == 0 && source.starts_with('\u{feff}') {
        offset += '\u{feff}'.len_utf8();
    }
    while offset < source.len() {
        while let Some(ch) = source[offset..].chars().next() {
            if ch.is_whitespace() {
                offset += ch.len_utf8();
            } else {
                break;
            }
        }
        if source[offset..].starts_with('\'') {
            if let Some(rel_nl) = source[offset..].find('\n') {
                offset += rel_nl + 1;
                continue;
            }
            return source.len();
        }
        if source[offset..].starts_with("/'") {
            if let Some(close_rel) = source[offset + 2..].find("'/") {
                offset += 2 + close_rel + 2;
                continue;
            }
            // Leave unterminated block comments unskipped so callers diagnose them.
            return offset;
        }
        break;
    }
    offset
}

fn current_line_bounds(source: &str, start: usize) -> (usize, usize) {
    let rest = &source[start..];
    if let Some(rel_nl) = rest.find('\n') {
        let raw_end = start + rel_nl;
        let line_end = if raw_end > start && source.as_bytes()[raw_end - 1] == b'\r' {
            raw_end - 1
        } else {
            raw_end
        };
        (line_end, raw_end + 1)
    } else {
        let line_end = if source.len() > start && source.as_bytes()[source.len() - 1] == b'\r' {
            source.len() - 1
        } else {
            source.len()
        };
        (line_end, source.len())
    }
}

fn trimmed_line_slice(source: &str, start: usize, end: usize) -> (usize, usize, &str) {
    let line = &source[start..end];
    let trimmed_start_rel = line.len() - line.trim_start().len();
    let trimmed = line[trimmed_start_rel..].trim_end();
    let trimmed_start = start + trimmed_start_rel;
    let trimmed_end = trimmed_start + trimmed.len();
    (trimmed_start, trimmed_end, trimmed)
}

fn strip_inline_header_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut prev_ws = false;
    for (idx, ch) in line.char_indices() {
        if ch == '"' {
            in_quotes = !in_quotes;
            prev_ws = false;
            continue;
        }
        if ch == '\'' && !in_quotes && prev_ws {
            return line[..idx].trim_end();
        }
        prev_ws = ch.is_whitespace();
    }
    line.trim_end()
}

fn is_marker_boundary(rest: &str) -> bool {
    rest.is_empty() || rest.starts_with(char::is_whitespace)
}

fn strip_ascii_prefix<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let head = line.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then_some(&line[prefix.len()..])
}

fn matches_marker(line: &str, marker: &str) -> bool {
    strip_ascii_prefix(line, marker).is_some_and(is_marker_boundary)
}

fn find_block_marker_kind(line: &str, prefix: &str) -> Option<&'static str> {
    let rest_after_prefix = strip_ascii_prefix(line, prefix)?;
    BLOCK_MARKER_KINDS
        .iter()
        .copied()
        .find(|kind| strip_ascii_prefix(rest_after_prefix, kind).is_some_and(is_marker_boundary))
}

pub(super) fn extract_single_specialized_block<'a>(
    source: &'a str,
    family: SpecializedFamily,
    start_offset: usize,
) -> Result<Cow<'a, str>, Diagnostic> {
    let (first_end, first_body_offset) = current_line_bounds(source, start_offset);
    let (first_trimmed_start, first_trimmed_end, _) =
        trimmed_line_slice(source, start_offset, first_end);

    let mut cursor = first_body_offset;
    let mut close_end: Option<(usize, &str)> = None;
    while cursor < source.len() {
        let (line_end, next_cursor) = current_line_bounds(source, cursor);
        let (trimmed_start, trimmed_end, trimmed_line) =
            trimmed_line_slice(source, cursor, line_end);
        cursor = next_cursor;

        let end_tag = [family]
            .into_iter()
            .chain(family.alias())
            .map(SpecializedFamily::end_tag)
            .find(|tag| matches_marker(trimmed_line, tag));
        if let Some(end_tag) = end_tag {
            close_end = Some((trimmed_start + end_tag.len(), end_tag));
            break;
        }
        let span = Span::new(trimmed_start, trimmed_end);
        if let Some(other_kind) = find_block_marker_kind(trimmed_line, "@end") {
            return Err(Diagnostic::error_code(
                "E_BLOCK_MISMATCH",
                format!(
                    "closing marker `@end{other_kind}` does not match opening `{}`",
                    family.start_tag()
                ),
            )
            .with_span(span));
        }
        if let Some(next_kind) = find_block_marker_kind(trimmed_line, "@start") {
            return Err(Diagnostic::error_code(
                "E_SPECIALIZED_MULTI_BLOCK_UNSUPPORTED",
                format!(
                    "multiple diagram blocks are not supported in specialized rendering: found `@start{next_kind}` before closing `{}`; render each block separately",
                    family.end_tag()
                ),
            )
            .with_span(span));
        }
    }

    let Some((block_end, closing_tag)) = close_end else {
        return Err(Diagnostic::error_code(
            "E_SPECIALIZED_UNCLOSED_BLOCK",
            format!(
                "opening `{}` is missing a closing `{}`",
                family.start_tag(),
                family.end_tag()
            ),
        )
        .with_span(Span::new(first_trimmed_start, first_trimmed_end)));
    };

    let trailing_offset = skip_outside_trivia(source, block_end);
    if trailing_offset < source.len() {
        return Err(trailing_content_diagnostic(source, trailing_offset, family));
    }

    // Normalize the opening header line before handing off to `strip_block`
    // (which offsets body by `first_line.len() + 1` and would mis-slice on
    // CRLF, trailing Unicode whitespace, or inline header comments).
    let raw_header = &source[start_offset..first_end];
    let clean_header = strip_inline_header_comment(raw_header);
    let has_crlf_after_header = source[first_end..].starts_with("\r\n");
    let uses_alias = closing_tag != family.end_tag();
    if clean_header.len() == raw_header.len() && !has_crlf_after_header && !uses_alias {
        Ok(Cow::Borrowed(&source[start_offset..block_end]))
    } else {
        let body_and_close = &source[first_body_offset..block_end];
        let mut normalized = String::with_capacity(clean_header.len() + 1 + body_and_close.len());
        normalized.push_str(clean_header);
        normalized.push('\n');
        normalized.push_str(body_and_close);
        if uses_alias {
            // `strip_block` only strips the family's own tag.
            normalized.truncate(normalized.len() - closing_tag.len());
            normalized.push_str(family.end_tag());
        }
        Ok(Cow::Owned(normalized))
    }
}

fn trailing_content_diagnostic(
    source: &str,
    trailing_offset: usize,
    family: SpecializedFamily,
) -> Diagnostic {
    let (line_end, _) = current_line_bounds(source, trailing_offset);
    let (trimmed_start, trimmed_end, trimmed_line) =
        trimmed_line_slice(source, trailing_offset, line_end);
    let span = Span::new(trimmed_start, trimmed_end);

    if let Some(next_kind) = find_block_marker_kind(trimmed_line, "@start") {
        Diagnostic::error_code(
            "E_SPECIALIZED_MULTI_BLOCK_UNSUPPORTED",
            format!(
                "multiple diagram blocks are not supported in specialized rendering: found `@start{next_kind}` after `{}`; render each block separately",
                family.end_tag()
            ),
        )
        .with_span(span)
    } else if let Some(end_kind) = find_block_marker_kind(trimmed_line, "@end") {
        Diagnostic::error_code(
            "E_SPECIALIZED_UNEXPECTED_END",
            format!(
                "unexpected closing marker `@end{end_kind}` after `{}`",
                family.end_tag()
            ),
        )
        .with_span(span)
    } else {
        Diagnostic::error_code(
            "E_SPECIALIZED_MULTI_BLOCK_UNSUPPORTED",
            format!(
                "trailing content after `{}` is not supported in specialized rendering; render each block separately",
                family.end_tag()
            ),
        )
        .with_span(span)
    }
}
