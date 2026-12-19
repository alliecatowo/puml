/// Specialized diagram renderers for @startregex, @startebnf,
/// @startmath/@startlatex, and @startditaa diagram families.
///
/// These bypass the main AST parser pipeline and implement their own
/// mini-parsers and SVG renderers.
///
/// Note: @startchart is NOT handled here. It goes through the normal
/// AST parse → normalize → render_chart_svg pipeline.
mod ditaa;
mod ebnf;
mod math;
mod railroad;
mod regex;
mod shared;

use std::borrow::Cow;

use crate::diagnostic::Diagnostic;
use crate::source::Span;

use ditaa::render_ditaa;
use ebnf::render_ebnf;
use math::{render_latex, render_math};
use regex::render_regex;

pub(crate) use ditaa::render_ditaa_from_parts;
pub(crate) use math::render_math_from_parts;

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

/// Try to render `source` as one of the specialized diagram families.
/// Returns `Some(svg)` if the source is recognized, `None` otherwise.
pub fn try_render_specialized(source: &str) -> Option<Result<String, Diagnostic>> {
    let (family, start_offset) = detect_specialized_start(source)?;
    let block = match extract_single_specialized_block(source, family, start_offset) {
        Ok(block) => block,
        Err(diagnostic) => return Some(Err(diagnostic)),
    };
    Some(match family {
        SpecializedFamily::Regex => render_regex(block.as_ref()),
        SpecializedFamily::Ebnf => render_ebnf(block.as_ref()),
        SpecializedFamily::Math => render_math(block.as_ref()),
        SpecializedFamily::Latex => render_latex(block.as_ref()),
        SpecializedFamily::Ditaa => render_ditaa(block.as_ref()),
    })
}

pub fn is_specialized_source(source: &str) -> bool {
    detect_specialized_start(source).is_some()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpecializedFamily {
    Regex,
    Ebnf,
    Math,
    Latex,
    Ditaa,
}

impl SpecializedFamily {
    const ALL: [Self; 5] = [
        Self::Regex,
        Self::Ebnf,
        Self::Math,
        Self::Latex,
        Self::Ditaa,
    ];

    fn start_tag(self) -> &'static str {
        match self {
            Self::Regex => "@startregex",
            Self::Ebnf => "@startebnf",
            Self::Math => "@startmath",
            Self::Latex => "@startlatex",
            Self::Ditaa => "@startditaa",
        }
    }

    fn end_tag(self) -> &'static str {
        match self {
            Self::Regex => "@endregex",
            Self::Ebnf => "@endebnf",
            Self::Math => "@endmath",
            Self::Latex => "@endlatex",
            Self::Ditaa => "@endditaa",
        }
    }
}

fn detect_specialized_start(source: &str) -> Option<(SpecializedFamily, usize)> {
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

fn extract_single_specialized_block<'a>(
    source: &'a str,
    family: SpecializedFamily,
    start_offset: usize,
) -> Result<Cow<'a, str>, Diagnostic> {
    let (first_end, first_body_offset) = current_line_bounds(source, start_offset);
    let (first_trimmed_start, first_trimmed_end, _) =
        trimmed_line_slice(source, start_offset, first_end);

    let mut cursor = first_body_offset;
    let mut close_end: Option<usize> = None;
    while cursor < source.len() {
        let (line_end, next_cursor) = current_line_bounds(source, cursor);
        let (trimmed_start, trimmed_end, trimmed_line) =
            trimmed_line_slice(source, cursor, line_end);
        cursor = next_cursor;

        if matches_marker(trimmed_line, family.end_tag()) {
            close_end = Some(trimmed_start + family.end_tag().len());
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

    let Some(block_end) = close_end else {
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
    if clean_header.len() == raw_header.len() && !has_crlf_after_header {
        Ok(Cow::Borrowed(&source[start_offset..block_end]))
    } else {
        let body_and_close = &source[first_body_offset..block_end];
        let mut normalized = String::with_capacity(clean_header.len() + 1 + body_and_close.len());
        normalized.push_str(clean_header);
        normalized.push('\n');
        normalized.push_str(body_and_close);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::diagnostic_category;
    use crate::{render_source_to_svgs, DiagnosticCategory};

    #[test]
    fn single_specialized_blocks_render_for_all_families() {
        let cases = [
            "@startregex\n[a-z]+\n@endregex\n",
            "@startebnf\nrule = 'a' | 'b' ;\n@endebnf\n",
            "@startmath\nf(x) = x^2\n@endmath\n",
            "@startlatex\n\\frac{a}{b}\n@endlatex\n",
            "@startditaa\n+---+\n| A |\n+---+\n@endditaa\n",
            "\u{feff}  @StartRegex \"Digits\"\r\n\\d+\r\n@EndRegex\r\n' trailing comment\r\n",
            "@startditaa scale=2\n+---+\n| B |\n+---+\n@endditaa\n",
        ];

        for source in cases {
            assert!(
                is_specialized_source(source),
                "expected specialized: {source:?}"
            );
            let svg = try_render_specialized(source)
                .expect("recognized specialized source")
                .expect("valid specialized block renders");
            assert!(svg.contains("<svg"), "expected svg output for: {source:?}");
        }
    }

    #[test]
    fn start_markers_with_suffixes_are_rejected_as_false_matches() {
        let false_markers = [
            "@startregex2\n[a-z]+\n@endregex2\n",
            "@startebnf_extra\na = 'x';\n@endebnf_extra\n",
            "@startmath-v2\nf(x) = x\n@endmath-v2\n",
            "@startlatexFoo\nx^2\n@endlatexFoo\n",
            "@startditaa123\n+---+\n@endditaa123\n",
            "@startmath😀\nf(x) = x\n@endmath\n",
        ];

        for source in false_markers {
            assert!(
                !is_specialized_source(source),
                "suffix marker should not match: {source:?}"
            );
            assert!(
                try_render_specialized(source).is_none(),
                "suffix marker should return None: {source:?}"
            );
        }
    }

    #[test]
    fn end_marker_with_suffix_is_not_treated_as_closing_tag() {
        let source = "@startmath\nf(x) = x^2\n@endmath2\n";
        let err = try_render_specialized(source)
            .expect("recognized opening tag")
            .expect_err("suffixed end tag must fail");
        assert!(
            err.message.contains("E_SPECIALIZED_UNCLOSED_BLOCK"),
            "unexpected error: {}",
            err.message
        );
    }

    #[test]
    fn specialized_block_followed_by_sequence_block_returns_explicit_unsupported_diagnostic() {
        let source = "@startmath\nf(x) = x^2\n@endmath\n@startuml\nAlice -> Bob : hi\n@enduml\n";

        let direct_err = try_render_specialized(source)
            .expect("recognized opening tag")
            .expect_err("must reject second block instead of swallowing it");
        assert!(
            direct_err
                .message
                .contains("E_SPECIALIZED_MULTI_BLOCK_UNSUPPORTED"),
            "unexpected error: {}",
            direct_err.message
        );
        assert_eq!(
            diagnostic_category(&direct_err.message, direct_err.severity),
            DiagnosticCategory::UnsupportedSyntax
        );
        assert_eq!(direct_err.line_col(source), Some((4, 1)));

        let api_err = render_source_to_svgs(source)
            .expect_err("api must propagate multi-block specialized diagnostic");
        assert!(api_err
            .message
            .contains("E_SPECIALIZED_MULTI_BLOCK_UNSUPPORTED"));
    }

    #[test]
    fn multiple_specialized_blocks_same_or_different_family_are_rejected() {
        let same_family = "@startmath\na + b\n@endmath\n@startmath\nc + d\n@endmath\n";
        let diff_family =
            "@startregex\n[a-z]+\n@endregex\n@startditaa\n+---+\n| X |\n+---+\n@endditaa\n";

        for source in [same_family, diff_family] {
            let err = try_render_specialized(source)
                .expect("recognized opening tag")
                .expect_err("multiple specialized blocks must fail");
            assert!(
                err.message
                    .contains("E_SPECIALIZED_MULTI_BLOCK_UNSUPPORTED"),
                "unexpected error: {}",
                err.message
            );
        }
    }

    #[test]
    fn specialized_block_followed_by_unframed_content_is_rejected() {
        let source = "@startregex\n[a-z]+\n@endregex\nAlice -> Bob : hi\n";
        let err = try_render_specialized(source)
            .expect("recognized opening tag")
            .expect_err("trailing unframed content must fail");
        assert!(
            err.message
                .contains("E_SPECIALIZED_MULTI_BLOCK_UNSUPPORTED"),
            "unexpected error: {}",
            err.message
        );
        assert_eq!(err.line_col(source), Some((4, 1)));
    }

    #[test]
    fn nested_start_before_closing_specialized_block_is_rejected() {
        let source = "@startmath\na + b\n@startuml\nAlice -> Bob : hi\n@enduml\n";
        let err = try_render_specialized(source)
            .expect("recognized opening tag")
            .expect_err("nested @startuml must fail");
        assert!(
            err.message
                .contains("E_SPECIALIZED_MULTI_BLOCK_UNSUPPORTED"),
            "unexpected error: {}",
            err.message
        );
        assert_eq!(err.line_col(source), Some((3, 1)));
    }

    #[test]
    fn mismatched_or_unclosed_or_unexpected_end_markers_emit_explicit_diagnostics() {
        let mismatched_uml = "@startmath\nf(x) = x^2\n@enduml\n";
        let err = try_render_specialized(mismatched_uml)
            .expect("recognized opening tag")
            .expect_err("mismatched @enduml must fail");
        assert!(
            err.message.contains("E_BLOCK_MISMATCH"),
            "unexpected error: {}",
            err.message
        );

        let mismatched_latex = "@startmath\nf(x) = x^2\n@endlatex\n";
        let err = try_render_specialized(mismatched_latex)
            .expect("recognized opening tag")
            .expect_err("mismatched @endlatex must fail");
        assert!(
            err.message.contains("E_BLOCK_MISMATCH"),
            "unexpected error: {}",
            err.message
        );

        let unclosed = "@startregex\n[a-z]+\n";
        let err = try_render_specialized(unclosed)
            .expect("recognized opening tag")
            .expect_err("unclosed block must fail");
        assert!(
            err.message.contains("E_SPECIALIZED_UNCLOSED_BLOCK"),
            "unexpected error: {}",
            err.message
        );

        let unexpected_end = "@startmath\nf(x) = x^2\n@endmath\n@enduml\n";
        let err = try_render_specialized(unexpected_end)
            .expect("recognized opening tag")
            .expect_err("unexpected trailing @enduml must fail");
        assert!(
            err.message.contains("E_SPECIALIZED_UNEXPECTED_END"),
            "unexpected error: {}",
            err.message
        );
    }

    #[test]
    fn leading_and_trailing_comments_including_block_comments_are_supported_without_swallowing_second_block(
    ) {
        let valid = "' header comment\n/' block\ncomment '/\n@startmath ' inline comment\nf(x) = x^2\n@endmath ' done\n/' trailing '/\n";
        assert!(is_specialized_source(valid));
        let svg = try_render_specialized(valid)
            .expect("recognized after leading comments")
            .expect("valid specialized block renders");
        assert!(svg.contains("<svg"));
        assert!(!svg.contains("inline comment"));

        let api_svgs =
            render_source_to_svgs(valid).expect("api renders commented specialized block");
        assert_eq!(api_svgs.len(), 1);
        assert!(!api_svgs[0].contains("inline comment"));

        let multi = "' header comment\n/' block\ncomment '/\n@startmath ' inline\nf(x) = x^2\n@endmath\n@startuml\nAlice -> Bob : hi\n@enduml\n";
        let direct_err = try_render_specialized(multi)
            .expect("recognized after leading comments")
            .expect_err("trailing @startuml must fail");
        assert!(
            direct_err
                .message
                .contains("E_SPECIALIZED_MULTI_BLOCK_UNSUPPORTED"),
            "unexpected error: {}",
            direct_err.message
        );
        assert_eq!(direct_err.line_col(multi), Some((7, 1)));

        let api_err = render_source_to_svgs(multi)
            .expect_err("api must not swallow @startuml after commented specialized block");
        assert!(api_err
            .message
            .contains("E_SPECIALIZED_MULTI_BLOCK_UNSUPPORTED"));

        let unterminated_trailing = "@startmath\nf(x) = x^2\n@endmath\n/' unterminated\n";
        let err = try_render_specialized(unterminated_trailing)
            .expect("recognized opening tag")
            .expect_err("unterminated trailing block comment must fail");
        assert!(
            err.message
                .contains("E_SPECIALIZED_MULTI_BLOCK_UNSUPPORTED"),
            "unexpected error: {}",
            err.message
        );
        assert_eq!(err.line_col(unterminated_trailing), Some((4, 1)));
    }

    #[test]
    fn all_specialized_families_followed_by_sequence_block_are_rejected_through_api() {
        let cases = [
            "@startregex\n[a-z]+\n@endregex\n@startuml\nAlice -> Bob : hi\n@enduml\n",
            "@startebnf\nrule = 'a' ;\n@endebnf\n@startuml\nAlice -> Bob : hi\n@enduml\n",
            "@startmath\nf(x) = x^2\n@endmath\n@startuml\nAlice -> Bob : hi\n@enduml\n",
            "@startlatex\n\\frac{a}{b}\n@endlatex\n@startuml\nAlice -> Bob : hi\n@enduml\n",
            "@startditaa\n+---+\n| A |\n+---+\n@endditaa\n@startuml\nAlice -> Bob : hi\n@enduml\n",
        ];

        for source in cases {
            let err = render_source_to_svgs(source)
                .expect_err("api must reject second block after specialized family");
            assert!(
                err.message
                    .contains("E_SPECIALIZED_MULTI_BLOCK_UNSUPPORTED"),
                "unexpected error for {source:?}: {}",
                err.message
            );
            assert_eq!(err.line_col(source).map(|(_, col)| col), Some(1));
        }
    }

    #[test]
    fn crlf_and_trailing_whitespace_on_opening_line_preserve_body_and_ditaa_geometry() {
        let nbsp_math = "@startmath\u{a0}\nf(x) = x^2\n@endmath\n";
        let math_svg = try_render_specialized(nbsp_math)
            .expect("recognized opening tag with nbsp")
            .expect("nbsp after @startmath must not wipe body");
        assert!(math_svg.contains("<svg"));

        let lf_ditaa = "@startditaa\n+---+\n| A |\n+---+\n@endditaa\n";
        let crlf_ditaa = "@startditaa\r\n+---+\r\n| A |\r\n+---+\r\n@endditaa\r\n";
        let trailing_space_ditaa = "@startditaa   \n+---+\n| A |\n+---+\n@endditaa\n";

        let lf_svg = try_render_specialized(lf_ditaa)
            .expect("lf ditaa")
            .expect("lf ditaa renders");
        let crlf_svg = try_render_specialized(crlf_ditaa)
            .expect("crlf ditaa")
            .expect("crlf ditaa renders");
        let space_svg = try_render_specialized(trailing_space_ditaa)
            .expect("trailing space ditaa")
            .expect("trailing space ditaa renders");

        assert_eq!(crlf_svg, lf_svg);
        assert_eq!(space_svg, lf_svg);
    }

    #[test]
    fn same_line_trailing_block_or_content_after_end_marker_is_rejected() {
        let same_line_uml =
            "@startmath\nf(x) = x^2\n@endmath @startuml\nAlice -> Bob : hi\n@enduml\n";
        let err = try_render_specialized(same_line_uml)
            .expect("recognized opening tag")
            .expect_err("same-line @startuml after @endmath must fail");
        assert!(
            err.message
                .contains("E_SPECIALIZED_MULTI_BLOCK_UNSUPPORTED"),
            "unexpected error: {}",
            err.message
        );
        assert_eq!(err.line_col(same_line_uml), Some((3, 10)));

        let same_line_text = "@startmath\nf(x) = x^2\n@endmath extra\n";
        let err = try_render_specialized(same_line_text)
            .expect("recognized opening tag")
            .expect_err("same-line trailing content after @endmath must fail");
        assert!(
            err.message
                .contains("E_SPECIALIZED_MULTI_BLOCK_UNSUPPORTED"),
            "unexpected error: {}",
            err.message
        );
        assert_eq!(err.line_col(same_line_text), Some((3, 10)));

        let same_line_end = "@startmath\nf(x) = x^2\n@endmath @enduml\n";
        let err = try_render_specialized(same_line_end)
            .expect("recognized opening tag")
            .expect_err("same-line @enduml after @endmath must fail");
        assert!(
            err.message.contains("E_SPECIALIZED_UNEXPECTED_END"),
            "unexpected error: {}",
            err.message
        );
        assert_eq!(err.line_col(same_line_end), Some((3, 10)));
    }

    #[test]
    fn indented_mixed_case_and_bom_crlf_spans_point_to_offending_marker() {
        let source = "\u{feff}\r\n  @StartMath\r\nf(x) = x^2\r\n  @EndMath  \r\n  @StartUml\r\nAlice -> Bob : hi\r\n@enduml\r\n";
        let err = try_render_specialized(source)
            .expect("recognized opening tag")
            .expect_err("trailing @StartUml must fail");
        assert!(
            err.message
                .contains("E_SPECIALIZED_MULTI_BLOCK_UNSUPPORTED"),
            "unexpected error: {}",
            err.message
        );
        assert_eq!(err.line_col(source), Some((5, 3)));

        let non_ascii_end = "@startmath\nf(x) = x^2\n@endmath😀\n";
        let err = try_render_specialized(non_ascii_end)
            .expect("recognized opening tag")
            .expect_err("non-ascii suffixed end marker must not close block");
        assert!(
            err.message.contains("E_SPECIALIZED_UNCLOSED_BLOCK"),
            "unexpected error: {}",
            err.message
        );
        assert_eq!(err.line_col(non_ascii_end), Some((1, 1)));

        let trailing_suffix_start = "@startmath\nf(x) = x^2\n@endmath\n@startuml2\n";
        let err = try_render_specialized(trailing_suffix_start)
            .expect("recognized opening tag")
            .expect_err("trailing @startuml2 must fail as trailing content");
        assert!(
            err.message
                .contains("E_SPECIALIZED_MULTI_BLOCK_UNSUPPORTED"),
            "unexpected error: {}",
            err.message
        );
        assert_eq!(err.line_col(trailing_suffix_start), Some((4, 1)));
    }

    #[test]
    fn markers_embedded_mid_line_in_body_render_and_second_specialized_block_is_not_silently_dropped(
    ) {
        let ditaa_midline = "@startditaa\n+----------+\n| @endmath |\n+----------+\n@endditaa\n";
        let ditaa_svg = try_render_specialized(ditaa_midline)
            .expect("recognized ditaa")
            .expect("mid-line @endmath in ditaa body renders");
        assert!(ditaa_svg.contains("<svg"));

        let ebnf_midline = "@startebnf\nrule = '@startuml' ;\n@endebnf\n";
        let ebnf_svg = try_render_specialized(ebnf_midline)
            .expect("recognized ebnf")
            .expect("mid-line @startuml in ebnf body renders");
        assert!(ebnf_svg.contains("<svg"));

        let uml_then_math =
            "@startuml\nAlice -> Bob : hi\n@enduml\n@startmath\nf(x) = x^2\n@endmath\n";
        assert!(!is_specialized_source(uml_then_math));
        assert!(try_render_specialized(uml_then_math).is_none());
        let api_err = render_source_to_svgs(uml_then_math)
            .expect_err("api must reject specialized block after sequence block");
        assert!(
            api_err.message.contains("E_FAMILY_MIXED"),
            "unexpected error: {}",
            api_err.message
        );
    }
}
