//! Diagnostic JSON for the compile and render DTOs.

use puml::diagnostic::{diagnostic_category, diagnostic_code, offset_to_line_col, Severity};
use puml::source::Span;
use puml::{Diagnostic, NormalizedDocument};

/// Every normalization warning, including those from all pages of a
/// `newpage` family document.
pub(crate) fn model_warnings(model: &NormalizedDocument) -> Vec<&Diagnostic> {
    match model {
        NormalizedDocument::FamilyPages(pages) => {
            pages.iter().flat_map(|page| page.warnings.iter()).collect()
        }
        _ => puml::diagnostic::normalized_warnings(model)
            .iter()
            .collect(),
    }
}

/// Error shape returned by the `render_svgs_json*` entry points.
pub(crate) fn error_json(source: &str, diagnostic: Diagnostic) -> String {
    serde_json::json!({
        "error": clamp_span(source, diagnostic).to_json_with_source(source),
    })
    .to_string()
}

/// Entry of the compile DTO `diagnostics` array.
pub(crate) fn language_json(source: &str, diagnostic: &Diagnostic) -> serde_json::Value {
    let diagnostic = clamp_span(source, diagnostic.clone());
    let positions = match (&diagnostic.source, diagnostic.span) {
        (Some(origin), _) => Some((
            (origin.line, origin.column),
            (origin.line, origin.column + origin.span.len().max(1)),
        )),
        (None, Some(span)) => Some((
            offset_to_line_col(source, span.start),
            offset_to_line_col(source, span.end),
        )),
        (None, None) => None,
    };
    let origin = diagnostic.source.as_ref();

    serde_json::json!({
        "code": diagnostic_code(&diagnostic.message),
        "severity": severity_name(diagnostic.severity),
        "category": diagnostic_category(&diagnostic.message, diagnostic.severity).as_str(),
        "message": diagnostic.message,
        "file": origin.and_then(|s| s.file.clone()),
        "source": origin.and_then(|s| s.source_name.clone()),
        "includeStack": origin.map(|s| s.include_stack.clone()).unwrap_or_default(),
        "span": diagnostic.span.map(|span| serde_json::json!({
            "start": span.start,
            "end": span.end,
        })),
        "line": positions.map(|(start, _)| start.0),
        "column": positions.map(|(start, _)| start.1),
        "range": positions.map(|(start, end)| serde_json::json!({
            "start": { "line": start.0, "column": start.1 },
            "end": { "line": end.0, "column": end.1 },
        })),
    })
}

/// Spans computed against preprocessed text can fall inside a multi-byte
/// character (or past the end) of the original source; slicing there panics.
fn clamp_span(source: &str, mut diagnostic: Diagnostic) -> Diagnostic {
    if let Some(span) = diagnostic.span {
        let mut start = span.start.min(source.len());
        while !source.is_char_boundary(start) {
            start -= 1;
        }
        let mut end = span.end.clamp(start, source.len());
        while !source.is_char_boundary(end) {
            end -= 1;
        }
        if end <= start {
            end = start + source[start..].chars().next().map_or(0, char::len_utf8);
        }
        diagnostic.span = Some(Span::new(start, end));
    }
    diagnostic
}

fn severity_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
    }
}
