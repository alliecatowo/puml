//! In-browser puml renderer. Exposes `render_svg` / `render_svgs` to JS via
//! wasm-bindgen so the studio editor can render diagrams without a backend.

use puml::ast::DiagramKind;
use puml::diagnostic::{diagnostic_category, diagnostic_code, offset_to_line_col, Severity};
use puml::language_service::{language_service_surface_json, semantic_tokens, SemanticTokenKind};
use puml::source::Span;
use puml::{
    normalize_family, normalized_warnings, parse_with_pipeline_options,
    parse_with_pipeline_result_options, preprocess_with_pipeline_options,
    render_artifact_pages_from_model, Diagnostic, FrontendSelection, NormalizedDocument,
    ParsePipelineOptions,
};
use wasm_bindgen::prelude::*;

/// Render a single-page puml diagram to SVG. Multi-page diagrams return an
/// error; callers wanting multi-page should use [`render_svgs`].
#[wasm_bindgen]
pub fn render_svg(source: &str) -> Result<String, JsValue> {
    let pages =
        render_svgs_for_frontend(source, FrontendSelection::Auto).map_err(diagnostic_to_js)?;
    if pages.len() > 1 {
        return Err(diagnostic_to_js(Diagnostic::error(
            "multiple pages detected; use render_svgs or render_svgs_json",
        )));
    }
    Ok(pages.into_iter().next().unwrap_or_default())
}

/// Render every page of a multi-page puml diagram to its own SVG string.
/// Uses the same specialized routing (`@startregex`, `@startebnf`, `@startmath`,
/// `@startlatex`, `@startditaa`) and diagnostics as [`compile_json`].
#[wasm_bindgen]
pub fn render_svgs(source: &str) -> Result<Box<[JsValue]>, JsValue> {
    render_svgs_for_frontend(source, FrontendSelection::Auto)
        .map(|pages| {
            pages
                .into_iter()
                .map(JsValue::from)
                .collect::<Vec<_>>()
                .into_boxed_slice()
        })
        .map_err(diagnostic_to_js)
}

/// JSON-encoded Studio compile DTO for browser/runtime callers.
/// Aligns family detection, specialized rendering (`@startregex`, `@startebnf`,
/// `@startmath`, `@startlatex` -> `"math"`, `@startditaa`), and diagnostics with
/// [`detect_family`] and [`render_svgs`].
#[wasm_bindgen]
pub fn compile_json(source: &str) -> String {
    compile_json_for_frontend(source, FrontendSelection::Auto)
}

/// JSON-encoded Studio compile DTO using an explicit frontend/dialect hint.
/// Aligns specialized family routing and unsupported-frontend diagnostics with
/// [`detect_family_with_frontend`] and [`render_svgs_json_with_frontend`].
#[wasm_bindgen]
pub fn compile_json_with_frontend(source: &str, frontend: &str) -> String {
    let frontend = match frontend_selection_from_hint(frontend) {
        Ok(frontend) => frontend,
        Err(diag) => return compile_error_json(source, "unknown", &diag, Vec::new()),
    };
    compile_json_for_frontend(source, frontend)
}

/// JSON-encoded language-service surface for Studio workers and editor adapters.
#[wasm_bindgen]
pub fn language_service_json() -> String {
    language_service_surface_json().to_string()
}

/// JSON-encoded render result: `{ ok: ["svg", ...] }` on success or
/// `{ error: <DiagnosticJson> }` on failure. Convenient for JS callers that
/// want a single round-trip without try/catch on every call.
#[wasm_bindgen]
pub fn render_svgs_json(source: &str) -> String {
    match render_svgs_for_frontend(source, FrontendSelection::Auto) {
        Ok(pages) => serde_json::json!({ "ok": pages }).to_string(),
        Err(diag) => serde_json::json!({
            "error": sanitize_diagnostic_for_source(source, diag).to_json_with_source(source),
        })
        .to_string(),
    }
}

/// JSON-encoded render result using an explicit frontend/dialect hint.
///
/// `frontend` accepts `auto`, `puml`, `plantuml`, `picouml`, `c4`, or `mermaid`
/// plus the Markdown fence aliases used by the site.
#[wasm_bindgen]
pub fn render_svgs_json_with_frontend(source: &str, frontend: &str) -> String {
    let frontend = match frontend_selection_from_hint(frontend) {
        Ok(frontend) => frontend,
        Err(diag) => {
            return serde_json::json!({
                "error": sanitize_diagnostic_for_source(source, diag).to_json_with_source(source),
            })
            .to_string();
        }
    };
    match render_svgs_for_frontend(source, frontend) {
        Ok(pages) => serde_json::json!({ "ok": pages }).to_string(),
        Err(diag) => serde_json::json!({
            "error": sanitize_diagnostic_for_source(source, diag).to_json_with_source(source),
        })
        .to_string(),
    }
}

/// Detect the diagram family of the source (sequence, class, state, ...).
/// Returns the family identifier from [`puml::DiagramFamily::as_str`] (including
/// specialized blocks such as `@startlatex` -> `"math"`), or an error if the
/// source fails to parse or violates specialized block boundaries.
#[wasm_bindgen]
pub fn detect_family(source: &str) -> Result<String, JsValue> {
    detect_family_for_frontend(source, FrontendSelection::Auto)
        .map(|f| f.as_str().to_string())
        .map_err(diagnostic_to_js)
}

/// Detect the diagram family using an explicit frontend/dialect hint.
#[wasm_bindgen]
pub fn detect_family_with_frontend(source: &str, frontend: &str) -> Result<String, JsValue> {
    let frontend = frontend_selection_from_hint(frontend).map_err(diagnostic_to_js)?;
    detect_family_for_frontend(source, frontend)
        .map(|f| f.as_str().to_string())
        .map_err(diagnostic_to_js)
}

fn render_svgs_for_frontend(
    source: &str,
    frontend: FrontendSelection,
) -> Result<Vec<String>, Diagnostic> {
    Ok(render_artifacts_for_frontend(source, frontend)?
        .into_iter()
        .map(|artifact| artifact.svg)
        .collect())
}

fn render_artifacts_for_frontend(
    source: &str,
    frontend: FrontendSelection,
) -> Result<Vec<puml::render::RenderArtifact>, Diagnostic> {
    let options = wasm_parse_options(frontend);
    let document = parse_with_pipeline_options(source, &options)?;
    if let Some(prepared) =
        prepare_specialized_for_document(source, frontend, document.kind, &options)?
    {
        return Ok(vec![render_specialized_artifact(&prepared)?]);
    }
    let model = normalize_family(document)?;
    Ok(render_artifact_pages_from_model(&model))
}

fn collect_model_warnings(model: &NormalizedDocument) -> Vec<&Diagnostic> {
    match model {
        NormalizedDocument::FamilyPages(pages) => {
            pages.iter().flat_map(|page| page.warnings.iter()).collect()
        }
        _ => normalized_warnings(model).iter().collect(),
    }
}

fn compile_json_for_frontend(source: &str, frontend: FrontendSelection) -> String {
    let options = wasm_parse_options(frontend);
    let parsed = match parse_with_pipeline_result_options(source, &options) {
        Ok(result) => result,
        Err(diag) => return compile_error_json(source, "unknown", &diag, Vec::new()),
    };

    match prepare_specialized_for_document(source, frontend, parsed.document.kind, &options) {
        Ok(Some(prepared)) => return compile_specialized_json(source, &prepared),
        Ok(None) => {}
        Err(diag) => return compile_error_json(source, "unknown", &diag, Vec::new()),
    }

    let detected_family = puml::registry::diagram_family_for_ast(parsed.document.kind).as_str();
    let mut raw_diagnostics = parsed.diagnostics;

    match normalize_family(parsed.document) {
        Ok(model) => {
            let diagnostics = raw_diagnostics
                .iter()
                .chain(collect_model_warnings(&model))
                .map(|diag| diagnostic_json_with_source(source, diag))
                .collect::<Vec<_>>();
            let artifacts = render_artifact_pages_from_model(&model);
            let pages = puml::output::render_output_pages_from_artifacts(
                &model,
                &artifacts,
                puml::output::OutputFormat::Svg,
                None,
            );
            let model_summary = puml::normalized_model_summary_to_json(&model);
            serde_json::json!({
                "schema": "puml.compile",
                "schemaVersion": 1,
                "ok": true,
                "family": detected_family,
                "pageCount": pages.len(),
                "pages": pages.iter().enumerate().map(|(index, page)| {
                    serde_json::json!({
                        "index": index,
                        "format": "svg",
                        "mediaType": "image/svg+xml",
                        "svg": page.content,
                        "artifact": page.artifact.map(artifact_json),
                    })
                }).collect::<Vec<_>>(),
                "model": model_summary,
                "scene": puml::normalized_artifact_scene_summary_to_json(&model, &artifacts),
                "diagnostics": diagnostics,
                "semanticTokens": semantic_tokens_json(source),
                "languageService": language_service_surface_json(),
            })
            .to_string()
        }
        Err(diag) => {
            raw_diagnostics.push(diag.clone());
            let diagnostics = raw_diagnostics
                .iter()
                .map(|item| diagnostic_json_with_source(source, item))
                .collect::<Vec<_>>();
            compile_error_json(source, detected_family, &diag, diagnostics)
        }
    }
}

fn compile_specialized_json(source: &str, prepared: &PreparedSpecialized) -> String {
    let family = prepared.kind.family().as_str();
    match render_specialized_artifact(prepared) {
        Ok(artifact) => {
            let metadata = puml::output::RenderArtifactOutputMetadata::from_artifact(&artifact);
            let model_summary = serde_json::json!({
                "kind": prepared.kind.model_kind_name(),
                "warnings": 0,
            });
            let scene = serde_json::json!({
                "kind": prepared.kind.model_kind_name(),
                "typed": false,
                "available": false,
                "sceneAvailability": scene_availability_name(metadata.scene_availability),
                "summary": model_summary.clone(),
            });
            serde_json::json!({
                "schema": "puml.compile",
                "schemaVersion": 1,
                "ok": true,
                "family": family,
                "pageCount": 1,
                "pages": [{
                    "index": 0,
                    "format": "svg",
                    "mediaType": "image/svg+xml",
                    "svg": artifact.svg,
                    "artifact": artifact_json(metadata),
                }],
                "model": model_summary,
                "scene": scene,
                "diagnostics": [],
                "semanticTokens": semantic_tokens_json(source),
                "languageService": language_service_surface_json(),
            })
            .to_string()
        }
        Err(diag) => compile_error_json(source, family, &diag, Vec::new()),
    }
}

fn compile_error_json(
    source: &str,
    family: &str,
    diag: &Diagnostic,
    diagnostics: Vec<serde_json::Value>,
) -> String {
    let diagnostics = if diagnostics.is_empty() {
        vec![diagnostic_json_with_source(source, diag)]
    } else {
        diagnostics
    };
    serde_json::json!({
        "schema": "puml.compile",
        "schemaVersion": 1,
        "ok": false,
        "family": family,
        "pageCount": 0,
        "pages": [],
        "diagnostics": diagnostics,
        "semanticTokens": semantic_tokens_json(source),
        "languageService": language_service_surface_json(),
    })
    .to_string()
}

fn artifact_json(metadata: puml::output::RenderArtifactOutputMetadata) -> serde_json::Value {
    serde_json::json!({
        "format": metadata.format.extension(),
        "sceneAvailability": scene_availability_name(metadata.scene_availability),
        "dimensions": metadata.dimensions.map(|dimensions| {
            serde_json::json!({
                "width": dimensions.width,
                "height": dimensions.height,
                "viewBox": dimensions.view_box.map(|rect| {
                    serde_json::json!({
                        "x": rect.origin.x,
                        "y": rect.origin.y,
                        "width": rect.size.width,
                        "height": rect.size.height,
                    })
                })
            })
        }),
        "diagnostics": metadata.diagnostics,
    })
}

fn scene_availability_name(availability: puml::render_core::SceneAvailability) -> &'static str {
    match availability {
        puml::render_core::SceneAvailability::TypedScene => "TypedScene",
        puml::render_core::SceneAvailability::NotMigrated => "NotMigrated",
        puml::render_core::SceneAvailability::Unsupported => "Unsupported",
    }
}

fn detect_family_for_frontend(
    source: &str,
    frontend: FrontendSelection,
) -> Result<puml::DiagramFamily, Diagnostic> {
    let options = wasm_parse_options(frontend);
    let document = parse_with_pipeline_options(source, &options)?;
    if let Some(prepared) =
        prepare_specialized_for_document(source, frontend, document.kind, &options)?
    {
        return Ok(prepared.kind.family());
    }
    Ok(puml::registry::diagram_family_for_ast(document.kind))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpecializedKind {
    Regex,
    Ebnf,
    Math,
    Latex,
    Ditaa,
}

impl SpecializedKind {
    fn family(self) -> puml::DiagramFamily {
        match self {
            Self::Regex => puml::DiagramFamily::Regex,
            Self::Ebnf => puml::DiagramFamily::Ebnf,
            Self::Math | Self::Latex => puml::DiagramFamily::Math,
            Self::Ditaa => puml::DiagramFamily::Ditaa,
        }
    }

    fn model_kind_name(self) -> &'static str {
        match self {
            Self::Regex => "Regex",
            Self::Ebnf => "Ebnf",
            Self::Math | Self::Latex => "Math",
            Self::Ditaa => "Ditaa",
        }
    }

    fn start_marker(self) -> &'static str {
        match self {
            Self::Regex => "@startregex",
            Self::Ebnf => "@startebnf",
            Self::Math => "@startmath",
            Self::Latex => "@startlatex",
            Self::Ditaa => "@startditaa",
        }
    }

    fn end_marker(self) -> &'static str {
        match self {
            Self::Regex => "@endregex",
            Self::Ebnf => "@endebnf",
            Self::Math => "@endmath",
            Self::Latex => "@endlatex",
            Self::Ditaa => "@endditaa",
        }
    }

    fn mismatched_sibling_end_marker(self, line: &str) -> Option<&'static str> {
        match self {
            Self::Math if has_block_marker(line, "@endlatex") => Some("@endlatex"),
            Self::Latex if has_block_marker(line, "@endmath") => Some("@endmath"),
            _ => None,
        }
    }

    fn from_start_line(line: &str) -> Option<Self> {
        let candidates = [
            ("@startregex", Self::Regex),
            ("@startebnf", Self::Ebnf),
            ("@startmath", Self::Math),
            ("@startlatex", Self::Latex),
            ("@startditaa", Self::Ditaa),
        ];
        candidates
            .into_iter()
            .find_map(|(marker, kind)| has_block_marker(line, marker).then_some(kind))
    }
}

struct PreparedSpecialized {
    kind: SpecializedKind,
    block_source: String,
    start_span: Option<Span>,
}

fn is_specialized_ast_kind(kind: DiagramKind) -> bool {
    matches!(
        kind,
        DiagramKind::Regex | DiagramKind::Ebnf | DiagramKind::Math | DiagramKind::Ditaa
    )
}

fn has_block_marker(line: &str, marker: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    if !lower.starts_with(marker) {
        return false;
    }
    let rest = &line[marker.len()..];
    rest.is_empty() || rest.starts_with(char::is_whitespace)
}

fn strip_inline_plantuml_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (idx, ch) in line.char_indices() {
        if ch == '"' {
            in_quotes = !in_quotes;
            continue;
        }
        if ch == '\''
            && !in_quotes
            && !line[idx + ch.len_utf8()..]
                .chars()
                .next()
                .is_some_and(|next| next.is_ascii_alphabetic())
        {
            return &line[..idx];
        }
    }
    line
}

fn with_optional_span(diag: Diagnostic, span: Option<Span>) -> Diagnostic {
    match span {
        Some(span) => diag.with_span(span),
        None => diag,
    }
}

fn span_for_source_line(source: &str, preprocessed: &str, line_index: usize) -> Option<Span> {
    if source.lines().count() != preprocessed.lines().count() {
        return None;
    }
    let mut offset = 0usize;
    for (idx, line_with_ending) in source.split_inclusive('\n').enumerate() {
        let raw_line = line_with_ending.trim_end_matches(['\r', '\n']);
        if idx == line_index {
            let leading_ws = raw_line.len() - raw_line.trim_start().len();
            let trimmed = raw_line.trim();
            let start = offset + leading_ws;
            let end = start
                + trimmed
                    .len()
                    .max(1)
                    .min(raw_line.len().saturating_sub(leading_ws));
            return Some(Span::new(start, end.max(start)));
        }
        offset += line_with_ending.len();
    }
    None
}

fn strip_block_comments_for_line(
    raw_line: &str,
    in_puml_comment: &mut bool,
    in_pico_comment: &mut bool,
    allow_pico_comments: bool,
) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(raw_line.len());
    let mut orig_indices = Vec::with_capacity(raw_line.len());
    let mut i = 0usize;

    while i < raw_line.len() {
        if *in_puml_comment {
            if raw_line[i..].starts_with("'/") {
                *in_puml_comment = false;
                i += 2;
                continue;
            }
            let Some(ch) = raw_line[i..].chars().next() else {
                break;
            };
            i += ch.len_utf8();
            continue;
        }
        if allow_pico_comments && *in_pico_comment {
            if raw_line[i..].starts_with("*/]") {
                *in_pico_comment = false;
                i += 3;
                continue;
            }
            let Some(ch) = raw_line[i..].chars().next() else {
                break;
            };
            i += ch.len_utf8();
            continue;
        }
        if raw_line[i..].starts_with("/'") {
            *in_puml_comment = true;
            i += 2;
            continue;
        }
        if allow_pico_comments && raw_line[i..].starts_with("[/*") {
            *in_pico_comment = true;
            i += 3;
            continue;
        }
        let Some(ch) = raw_line[i..].chars().next() else {
            break;
        };
        let char_len = ch.len_utf8();
        out.push(ch);
        for byte_offset in 0..char_len {
            orig_indices.push(i + byte_offset);
        }
        i += char_len;
    }

    (out, orig_indices)
}

fn collect_specialized_start_spans(
    source: &str,
    allow_pico_comments: bool,
) -> Vec<(SpecializedKind, Span)> {
    let mut spans = Vec::new();
    let mut offset = 0usize;
    let mut in_puml_comment = false;
    let mut in_pico_comment = false;

    for line_with_ending in source.split_inclusive('\n') {
        let raw_line = line_with_ending.trim_end_matches(['\r', '\n']);
        let (stripped, orig_indices) = strip_block_comments_for_line(
            raw_line,
            &mut in_puml_comment,
            &mut in_pico_comment,
            allow_pico_comments,
        );
        let uncommented = strip_inline_plantuml_comment(&stripped);
        let leading_ws = uncommented.len() - uncommented.trim_start().len();
        let trimmed = uncommented.trim();
        if let Some(kind) = SpecializedKind::from_start_line(trimmed) {
            let trimmed_end = leading_ws + trimmed.len();
            if let (Some(&start_in_line), Some(&last_in_line)) = (
                orig_indices.get(leading_ws),
                trimmed_end
                    .checked_sub(1)
                    .and_then(|idx| orig_indices.get(idx)),
            ) {
                spans.push((
                    kind,
                    Span::new(offset + start_in_line, offset + last_in_line + 1),
                ));
            }
        }
        offset += line_with_ending.len();
    }

    spans
}

fn first_specialized_start_span(source: &str, frontend: FrontendSelection) -> Option<Span> {
    collect_specialized_start_spans(source, matches!(frontend, FrontendSelection::Picouml))
        .into_iter()
        .next()
        .map(|(_, span)| span)
}

fn unique_specialized_start_span(source: &str, expected_kind: SpecializedKind) -> Option<Span> {
    let mut matches = collect_specialized_start_spans(source, false)
        .into_iter()
        .filter_map(|(kind, span)| (kind == expected_kind).then_some(span));
    let first = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    Some(first)
}

fn prepare_specialized_for_document(
    source: &str,
    frontend: FrontendSelection,
    kind: DiagramKind,
    options: &ParsePipelineOptions,
) -> Result<Option<PreparedSpecialized>, Diagnostic> {
    if !is_specialized_ast_kind(kind) {
        return Ok(None);
    }

    if !matches!(
        frontend,
        FrontendSelection::Auto | FrontendSelection::Plantuml
    ) {
        let family = puml::registry::diagram_family_for_ast(kind).as_str();
        let diag = match frontend {
            FrontendSelection::Picouml => Diagnostic::error_code(
                "E_PICOUML_FAMILY_UNSUPPORTED",
                format!(
                    "picouml frontend does not support specialized `{family}` diagrams; use `auto` or `plantuml`"
                ),
            ),
            FrontendSelection::Mermaid => Diagnostic::error_code(
                "E_MERMAID_FAMILY_UNSUPPORTED",
                format!(
                    "mermaid frontend does not support specialized `{family}` diagrams; use `auto` or `plantuml`"
                ),
            ),
            FrontendSelection::Auto | FrontendSelection::Plantuml => unreachable!(),
        };
        return Err(with_optional_span(
            diag,
            first_specialized_start_span(source, frontend),
        ));
    }

    let preprocessed = preprocess_with_pipeline_options(source, options)?;
    extract_single_specialized_block(source, &preprocessed, kind).map(Some)
}

fn extract_single_specialized_block(
    source: &str,
    preprocessed: &str,
    expected_kind: DiagramKind,
) -> Result<PreparedSpecialized, Diagnostic> {
    let mut active_kind: Option<SpecializedKind> = None;
    let mut block_lines: Vec<String> = Vec::new();
    let mut start_span: Option<Span> = None;
    let mut completed: Option<PreparedSpecialized> = None;

    for (line_index, raw_line) in preprocessed.lines().enumerate() {
        let trimmed = raw_line.trim();
        if let Some(kind) = active_kind {
            if has_block_marker(trimmed, kind.end_marker()) {
                block_lines.push(kind.end_marker().to_string());
                completed = Some(PreparedSpecialized {
                    kind,
                    block_source: block_lines.join("\n"),
                    start_span,
                });
                block_lines.clear();
                active_kind = None;
                continue;
            }
            if let Some(mismatched_end) = kind.mismatched_sibling_end_marker(trimmed) {
                return Err(with_optional_span(
                    Diagnostic::error_code(
                        "E_BLOCK_MISMATCH",
                        format!(
                            "closing marker `{mismatched_end}` does not match opening `{}` (expected `{}`)",
                            kind.start_marker(),
                            kind.end_marker()
                        ),
                    ),
                    span_for_source_line(source, preprocessed, line_index),
                ));
            }
            block_lines.push(raw_line.to_string());
            continue;
        }

        if trimmed.is_empty() || trimmed.starts_with('\'') {
            continue;
        }

        let line = strip_inline_plantuml_comment(raw_line).trim();
        if line.is_empty() || line.starts_with('"') {
            continue;
        }

        if let Some(kind) = SpecializedKind::from_start_line(line) {
            if completed.is_some() {
                return Err(with_optional_span(
                    Diagnostic::error_code(
                        "E_SPECIALIZED_UNSUPPORTED",
                        format!(
                            "multiple specialized `{}` blocks in one document are not supported",
                            kind.family().as_str()
                        ),
                    ),
                    span_for_source_line(source, preprocessed, line_index),
                ));
            }
            active_kind = Some(kind);
            start_span = span_for_source_line(source, preprocessed, line_index)
                .or_else(|| unique_specialized_start_span(source, kind));
            block_lines.push(line.to_string());
            continue;
        }

        let message = match &completed {
            Some(done) => format!(
                "unexpected content outside `{}`...`{}` block",
                done.kind.start_marker(),
                done.kind.end_marker()
            ),
            None => format!(
                "unexpected content before specialized `{}` block",
                puml::registry::diagram_family_for_ast(expected_kind).as_str()
            ),
        };
        return Err(with_optional_span(
            Diagnostic::error_code("E_SPECIALIZED_UNSUPPORTED", message),
            span_for_source_line(source, preprocessed, line_index),
        ));
    }

    if active_kind.is_some() {
        return Err(with_optional_span(
            Diagnostic::error_code(
                "E_SPECIALIZED_UNSUPPORTED",
                format!(
                    "specialized `{}` block is unclosed",
                    puml::registry::diagram_family_for_ast(expected_kind).as_str()
                ),
            ),
            start_span,
        ));
    }

    completed.ok_or_else(|| {
        Diagnostic::error_code(
            "E_SPECIALIZED_UNSUPPORTED",
            format!(
                "specialized `{}` block is incomplete or could not be extracted",
                puml::registry::diagram_family_for_ast(expected_kind).as_str()
            ),
        )
    })
}

fn render_specialized_artifact(
    prepared: &PreparedSpecialized,
) -> Result<puml::render::RenderArtifact, Diagnostic> {
    let result = puml::specialized::try_render_specialized(&prepared.block_source).ok_or_else(
        || {
            with_optional_span(
                Diagnostic::error_code(
                    "E_SPECIALIZED_UNSUPPORTED",
                    format!(
                        "specialized family `{}` is not supported by the specialized renderer",
                        prepared.kind.family().as_str()
                    ),
                ),
                prepared.start_span,
            )
        },
    )?;
    result
        .map(puml::render::RenderArtifact::svg_only)
        .map_err(|mut diag| {
            if prepared.kind == SpecializedKind::Latex
                && diag.message.contains("@startmath body is empty")
            {
                diag.message = diag
                    .message
                    .replace("@startmath body is empty", "@startlatex body is empty");
            }
            if diag.span.is_none() {
                with_optional_span(diag, prepared.start_span)
            } else {
                diag
            }
        })
}

fn wasm_parse_options(frontend: FrontendSelection) -> ParsePipelineOptions {
    ParsePipelineOptions {
        frontend,
        ..ParsePipelineOptions::default()
    }
}

fn frontend_selection_from_hint(raw: &str) -> Result<FrontendSelection, Diagnostic> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "auto" | "puml" | "pumlx" => Ok(FrontendSelection::Auto),
        "plantuml" | "uml" | "puml-sequence" | "uml-sequence" => Ok(FrontendSelection::Plantuml),
        "c4" => Ok(FrontendSelection::Plantuml),
        "mermaid" | "mmd" => Ok(FrontendSelection::Mermaid),
        "picouml" | "pico" => Ok(FrontendSelection::Picouml),
        other => Err(Diagnostic::error_code(
            "E_FRONTEND_UNKNOWN",
            format!("unknown frontend/dialect hint `{other}`"),
        )),
    }
}

fn diagnostic_to_js(diag: puml::Diagnostic) -> JsValue {
    JsValue::from_str(&diag.message)
}

fn clamp_char_boundary(source: &str, offset: usize) -> usize {
    let mut off = offset.min(source.len());
    while off > 0 && !source.is_char_boundary(off) {
        off -= 1;
    }
    off
}

fn span_end_char_boundary(source: &str, start: usize, end: usize) -> usize {
    let start = clamp_char_boundary(source, start);
    if end > start {
        let clamped_end = clamp_char_boundary(source, end);
        if clamped_end > start {
            return clamped_end;
        }
    }
    source[start..]
        .chars()
        .next()
        .map_or(start, |ch| start + ch.len_utf8())
}

fn sanitize_diagnostic_for_source(source: &str, mut diag: Diagnostic) -> Diagnostic {
    if let Some(span) = diag.span {
        let start = clamp_char_boundary(source, span.start);
        let end = span_end_char_boundary(source, start, span.end);
        diag.span = Some(Span::new(start, end));
    }
    diag
}

fn diagnostic_json_with_source(source: &str, diagnostic: &Diagnostic) -> serde_json::Value {
    let (line, column, range) = match (&diagnostic.source, diagnostic.span) {
        (Some(origin), _) => (
            Some(origin.line),
            Some(origin.column),
            Some(serde_json::json!({
                "start": {
                    "line": origin.line,
                    "column": origin.column,
                },
                "end": {
                    "line": origin.line,
                    "column": origin.column + origin.span.len().max(1),
                },
            })),
        ),
        (None, Some(span)) => {
            let start = clamp_char_boundary(source, span.start);
            let end = span_end_char_boundary(source, start, span.end);
            let (start_line, start_col) = offset_to_line_col(source, start);
            let (end_line, end_col) = offset_to_line_col(source, end);
            (
                Some(start_line),
                Some(start_col),
                Some(serde_json::json!({
                    "start": {
                        "line": start_line,
                        "column": start_col,
                    },
                    "end": {
                        "line": end_line,
                        "column": end_col,
                    },
                })),
            )
        }
        (None, None) => (None, None, None),
    };

    serde_json::json!({
        "code": diagnostic_code(&diagnostic.message),
        "severity": severity_name(diagnostic.severity),
        "category": diagnostic_category(&diagnostic.message, diagnostic.severity).as_str(),
        "message": diagnostic.message,
        "file": diagnostic.source.as_ref().and_then(|origin| origin.file.clone()),
        "source": diagnostic
            .source
            .as_ref()
            .and_then(|origin| origin.source_name.clone()),
        "includeStack": diagnostic
            .source
            .as_ref()
            .map(|origin| origin.include_stack.clone())
            .unwrap_or_default(),
        "span": diagnostic.span.map(|span| serde_json::json!({
            "start": span.start,
            "end": span.end,
        })),
        "line": line,
        "column": column,
        "range": range,
    })
}

fn severity_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
    }
}

fn semantic_tokens_json(source: &str) -> Vec<serde_json::Value> {
    semantic_tokens(source)
        .into_iter()
        .map(|token| {
            serde_json::json!({
                "start": token.span.start,
                "end": token.span.end,
                "kind": match token.kind {
                    SemanticTokenKind::Keyword => "keyword",
                    SemanticTokenKind::Operator => "operator",
                },
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn ok_pages(json: &str) -> Vec<String> {
        let parsed: Value = serde_json::from_str(json).expect("json");
        parsed["ok"]
            .as_array()
            .expect("ok pages")
            .iter()
            .map(|v| v.as_str().expect("svg").to_string())
            .collect()
    }

    #[test]
    fn render_json_with_frontend_routes_picouml_sequence() {
        let pages = ok_pages(&render_svgs_json_with_frontend(
            "@startpicouml\nAlice => Bob : request\n@endpicouml\n",
            "picouml",
        ));
        assert_eq!(pages.len(), 1);
        assert!(pages[0].contains("<svg"));
        assert!(pages[0].contains("request"));
    }

    #[test]
    fn compile_json_reports_pages_family_diagnostics_and_tokens() {
        let parsed: Value =
            serde_json::from_str(&compile_json("@startuml\nclass User\n@enduml\n")).expect("json");

        assert_eq!(parsed["schema"], "puml.compile");
        assert_eq!(parsed["schemaVersion"], 1);
        assert_eq!(parsed["ok"], true);
        assert_eq!(parsed["family"], "class");
        assert_eq!(parsed["pageCount"], 1);
        assert!(parsed["pages"][0]["svg"]
            .as_str()
            .expect("svg")
            .contains("User"));
        assert_eq!(parsed["pages"][0]["mediaType"], "image/svg+xml");
        assert_eq!(parsed["pages"][0]["artifact"]["format"], "svg");
        assert!(
            parsed["pages"][0]["artifact"]["dimensions"]["width"]
                .as_f64()
                .expect("artifact width")
                > 0.0
        );
        assert_eq!(parsed["model"]["kind"], "Class");
        assert_eq!(parsed["scene"]["kind"], "RenderScene");
        assert_eq!(parsed["scene"]["typed"], true);
        assert!(parsed["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .is_empty());
        assert!(parsed["semanticTokens"]
            .as_array()
            .expect("semantic tokens")
            .iter()
            .any(|token| token["kind"] == "keyword"));
        assert_eq!(parsed["languageService"]["schema"], "puml.languageService");
        assert!(parsed["languageService"]["completion"]["items"]
            .as_array()
            .expect("completion items")
            .iter()
            .any(|item| item["label"] == "component"));
    }

    #[test]
    fn language_service_json_reports_shared_editor_surface() {
        let parsed: Value = serde_json::from_str(&language_service_json()).expect("json");

        assert_eq!(parsed["schema"], "puml.languageService");
        assert!(parsed["families"]
            .as_array()
            .expect("families")
            .iter()
            .any(|family| family["name"] == "sequence"));
        assert!(parsed["completion"]["items"]
            .as_array()
            .expect("completion items")
            .iter()
            .any(|item| item["label"] == "ArrowColor"
                && item["documentation"]
                    .as_str()
                    .expect("documentation")
                    .contains("Value type: color")));
    }

    #[test]
    fn compile_json_with_frontend_preserves_mermaid_warning_contract() {
        let parsed: Value = serde_json::from_str(&compile_json_with_frontend(
            "flowchart LR\nclassDef hot fill:#fef3c7,stroke:#92400e\nA[API]:::hot --> B\n",
            "mermaid",
        ))
        .expect("json");

        assert_eq!(parsed["schema"], "puml.compile");
        assert_eq!(parsed["ok"], true);
        assert_eq!(parsed["family"], "component");
        assert_eq!(parsed["diagnostics"][0]["code"], "W_MERMAID_STYLE_PARTIAL");
    }

    #[test]
    fn render_json_with_frontend_routes_mermaid_class() {
        let pages = ok_pages(&render_svgs_json_with_frontend(
            "classDiagram\nclass User\nUser : +id\n",
            "mermaid",
        ));
        assert_eq!(pages.len(), 1);
        assert!(pages[0].contains("<svg"));
        assert!(pages[0].contains("User"));
    }

    #[test]
    fn render_json_with_frontend_supports_c4_alias() {
        let pages = ok_pages(&render_svgs_json_with_frontend(
            "@startuml\nPerson(u, \"User\")\nSystem(s, \"System\")\nRel(u, s, \"uses\")\n@enduml\n",
            "c4",
        ));
        assert_eq!(pages.len(), 1);
        assert!(pages[0].contains("<svg"));
        assert!(pages[0].contains("User") && pages[0].contains("System"));
    }

    #[test]
    fn render_json_with_frontend_rejects_unknown_hint() {
        let parsed: Value = serde_json::from_str(&render_svgs_json_with_frontend(
            "@startuml\nA -> B\n@enduml\n",
            "bogus",
        ))
        .expect("json");
        assert_eq!(parsed["error"]["code"], "E_FRONTEND_UNKNOWN");
    }

    #[test]
    fn internal_render_frontend_returns_all_pages_without_js_values() {
        let source = "@startuml\nAlice -> Bob: one\nnewpage two\nBob -> Alice: two\n@enduml\n";

        let pages =
            render_svgs_for_frontend(source, FrontendSelection::Auto).expect("multi-page render");
        assert_eq!(pages.len(), 2);
        assert!(pages[0].contains("one"));
        assert!(pages[1].contains("two"));
    }

    #[test]
    fn detect_family_covers_frontend_hints_and_errors() {
        assert_eq!(
            detect_family_for_frontend("@startuml\nstate Idle\n@enduml\n", FrontendSelection::Auto)
                .expect("detect state family"),
            puml::DiagramFamily::State
        );
        assert_eq!(
            detect_family_for_frontend("classDiagram\nclass User\n", FrontendSelection::Mermaid)
                .expect("detect mermaid class"),
            puml::DiagramFamily::Class
        );

        let err = frontend_selection_from_hint("unknown").expect_err("unknown frontend hint");
        assert!(err
            .message
            .contains("unknown frontend/dialect hint `unknown`"));
    }

    #[test]
    fn render_json_auto_routes_specialized_families_and_reports_parse_errors() {
        let specialized = ok_pages(&render_svgs_json("@startregex\n[A-Z]+\\d?\n@endregex\n"));
        assert_eq!(specialized.len(), 1);
        assert!(specialized[0].contains("<svg"));
        assert!(specialized[0].contains("[A-Z]"));

        let parsed: Value =
            serde_json::from_str(&render_svgs_json("@startuml\nAlice ->\n@enduml\n"))
                .expect("json");
        assert_eq!(parsed["error"]["code"], "E_ARROW_INVALID");
        assert!(parsed["error"]["message"].as_str().expect("message").len() > 8);
    }

    #[test]
    fn specialized_families_align_detect_family_compile_json_and_render_svgs() {
        let cases = [
            (
                "@startregex\n[A-Z]+\\d?\n@endregex\n",
                puml::DiagramFamily::Regex,
                "Regex",
                "[A-Z]",
            ),
            (
                "@startregex\ntitle Postal\nlocale fr\n[A-Z]+\\d?\n@endregex\n",
                puml::DiagramFamily::Regex,
                "Regex",
                "data-regex-locale=\"fr\"",
            ),
            (
                "@startebnf\nexpr = \"a\" | \"b\" ;\n@endebnf\n",
                puml::DiagramFamily::Ebnf,
                "Ebnf",
                "data-ebnf-style=\"customizable\"",
            ),
            (
                "@startmath\nE = mc^2\n@endmath\n",
                puml::DiagramFamily::Math,
                "Math",
                "<svg",
            ),
            (
                "@startlatex Energy\n\\frac{a}{b} = c^2\n@endlatex\n",
                puml::DiagramFamily::Math,
                "Math",
                "Energy",
            ),
            (
                "@startditaa\n+---+\n| A |\n+---+\n@endditaa\n",
                puml::DiagramFamily::Ditaa,
                "Ditaa",
                "<svg",
            ),
        ];

        for (source, expected_family, expected_model_kind, expected_snippet) in cases {
            for (frontend, hint) in [
                (FrontendSelection::Auto, "auto"),
                (FrontendSelection::Plantuml, "plantuml"),
            ] {
                let detected =
                    detect_family_for_frontend(source, frontend).expect("detect specialized");
                assert_eq!(detected, expected_family, "source: {source}");

                let rendered =
                    render_svgs_for_frontend(source, frontend).expect("render specialized");
                assert_eq!(rendered.len(), 1, "source: {source}");
                assert!(
                    rendered[0].contains(expected_snippet),
                    "expected `{expected_snippet}` in rendered SVG for {source}"
                );

                let render_json_pages = ok_pages(&render_svgs_json_with_frontend(source, hint));
                assert_eq!(render_json_pages, rendered, "source: {source}");

                let compiled: Value =
                    serde_json::from_str(&compile_json_with_frontend(source, hint)).expect("json");
                assert_eq!(compiled["schema"], "puml.compile");
                assert_eq!(compiled["schemaVersion"], 1);
                assert_eq!(compiled["ok"], true, "source: {source}");
                assert_eq!(
                    compiled["family"],
                    expected_family.as_str(),
                    "source: {source}"
                );
                assert_eq!(compiled["pageCount"], 1, "source: {source}");
                assert_eq!(
                    compiled["pages"][0]["svg"].as_str().expect("compiled svg"),
                    rendered[0],
                    "compile_json SVG must match render_svgs for {source}"
                );
                assert_eq!(compiled["pages"][0]["artifact"]["format"], "svg");
                assert!(
                    compiled["pages"][0]["artifact"]["dimensions"]["width"]
                        .as_f64()
                        .expect("specialized width")
                        > 0.0
                );
                assert_eq!(compiled["model"]["kind"], expected_model_kind);
                assert_eq!(compiled["scene"]["kind"], expected_model_kind);
                assert_eq!(compiled["scene"]["typed"], false);
                assert!(
                    compiled["diagnostics"]
                        .as_array()
                        .expect("diagnostics")
                        .is_empty(),
                    "expected no diagnostics for valid specialized source: {source}"
                );
            }
        }
    }

    #[test]
    fn invalid_specialized_inputs_align_detect_family_compile_json_and_render_svgs() {
        let empty_body_cases = [
            (
                "@startregex\n@endregex\n",
                puml::DiagramFamily::Regex,
                "E_REGEX_EMPTY",
            ),
            (
                "@startebnf\nnot a rule\n@endebnf\n",
                puml::DiagramFamily::Ebnf,
                "E_EBNF_EMPTY",
            ),
            (
                "@startmath\n@endmath\n",
                puml::DiagramFamily::Math,
                "E_MATH_EMPTY",
            ),
            (
                "@startlatex\n@endlatex\n",
                puml::DiagramFamily::Math,
                "E_MATH_EMPTY",
            ),
            (
                "@startditaa\n@endditaa\n",
                puml::DiagramFamily::Ditaa,
                "E_DITAA_EMPTY",
            ),
        ];

        for (source, expected_family, expected_code) in empty_body_cases {
            let detected = detect_family_for_frontend(source, FrontendSelection::Auto)
                .expect("family should still be detected for closed empty block");
            assert_eq!(detected, expected_family, "source: {source}");

            let render_err = render_svgs_for_frontend(source, FrontendSelection::Auto)
                .expect_err("empty specialized body must fail render");
            assert!(
                render_err.message.contains(expected_code),
                "expected `{expected_code}` in render error `{}`",
                render_err.message
            );

            let render_json: Value =
                serde_json::from_str(&render_svgs_json(source)).expect("render json");
            assert_eq!(render_json["error"]["code"], expected_code);
            assert_eq!(render_json["error"]["line"], 1);
            assert_eq!(render_json["error"]["column"], 1);

            let compiled: Value = serde_json::from_str(&compile_json(source)).expect("json");
            assert_eq!(compiled["ok"], false, "source: {source}");
            assert_eq!(compiled["family"], expected_family.as_str());
            assert_eq!(compiled["pageCount"], 0);
            assert!(compiled["pages"].as_array().expect("pages").is_empty());
            assert_eq!(compiled["diagnostics"][0]["code"], expected_code);
            assert_eq!(compiled["diagnostics"][0]["severity"], "error");
            assert_eq!(compiled["diagnostics"][0]["line"], 1);
            assert_eq!(compiled["diagnostics"][0]["column"], 1);
            assert_eq!(compiled["diagnostics"][0]["range"]["start"]["line"], 1);
            assert_eq!(compiled["diagnostics"][0]["range"]["start"]["column"], 1);
            if source.starts_with("@startlatex") {
                assert!(render_err.message.contains("@startlatex body is empty"));
                assert!(compiled["diagnostics"][0]["message"]
                    .as_str()
                    .expect("message")
                    .contains("@startlatex body is empty"));
            }
        }

        let boundary_error_cases = [
            ("@startregex\n[A-Z]+\n", None, 1, None),
            ("@startlatex\nE = mc^2\n", None, 1, None),
            (
                "@startregex\n[A-Z]+\n@enduml\n",
                Some("E_BLOCK_MISMATCH"),
                3,
                None,
            ),
            (
                "@startlatex\nE = mc^2\n@endmath\n",
                Some("E_BLOCK_MISMATCH"),
                3,
                Some("(expected `@endlatex`)"),
            ),
            (
                "@startmath\nE = mc^2\n@endlatex\n",
                Some("E_BLOCK_MISMATCH"),
                3,
                Some("(expected `@endmath`)"),
            ),
        ];

        for (source, expected_code, expected_line, expected_hint) in boundary_error_cases {
            let detect_err = detect_family_for_frontend(source, FrontendSelection::Auto)
                .expect_err("invalid boundary must fail detect_family");
            let render_err = render_svgs_for_frontend(source, FrontendSelection::Auto)
                .expect_err("invalid boundary must fail render_svgs");
            let compiled: Value = serde_json::from_str(&compile_json(source)).expect("json");

            assert_eq!(compiled["ok"], false, "source: {source}");
            assert_eq!(compiled["family"], "unknown", "source: {source}");
            assert_eq!(compiled["pageCount"], 0, "source: {source}");
            assert!(compiled["pages"].as_array().expect("pages").is_empty());
            assert!(!compiled["diagnostics"]
                .as_array()
                .expect("diagnostics")
                .is_empty());
            assert_eq!(compiled["diagnostics"][0]["line"], expected_line);
            assert_eq!(
                compiled["diagnostics"][0]["range"]["start"]["line"],
                expected_line
            );

            if let Some(code) = expected_code {
                assert!(
                    detect_err.message.contains(code),
                    "expected `{code}` in detect error `{}`",
                    detect_err.message
                );
                assert!(
                    render_err.message.contains(code),
                    "expected `{code}` in render error `{}`",
                    render_err.message
                );
                assert_eq!(compiled["diagnostics"][0]["code"], code);
            }
            if let Some(hint) = expected_hint {
                assert!(
                    detect_err.message.contains(hint),
                    "expected `{hint}` in detect error `{}`",
                    detect_err.message
                );
                assert!(
                    render_err.message.contains(hint),
                    "expected `{hint}` in render error `{}`",
                    render_err.message
                );
                assert!(compiled["diagnostics"][0]["message"]
                    .as_str()
                    .expect("message")
                    .contains(hint));
            }
        }

        let malformed_marker = "@startregexfoo\n[A-Z]+\n@endregexfoo\n";
        assert_eq!(
            detect_family_for_frontend(malformed_marker, FrontendSelection::Auto)
                .expect("malformed marker falls back to timing detection"),
            puml::DiagramFamily::Timing
        );
        let malformed_rendered =
            render_svgs_for_frontend(malformed_marker, FrontendSelection::Auto)
                .expect("malformed marker routes to generic timing renderer");
        assert_eq!(malformed_rendered.len(), 1);
        assert!(!malformed_rendered[0].contains("data-regex-locale"));
        let malformed_compiled: Value =
            serde_json::from_str(&compile_json(malformed_marker)).expect("json");
        assert_eq!(malformed_compiled["ok"], true);
        assert_eq!(malformed_compiled["family"], "timing");
        assert_eq!(malformed_compiled["pageCount"], 1);
        assert_eq!(
            malformed_compiled["pages"][0]["svg"].as_str().expect("svg"),
            malformed_rendered[0]
        );

        let unknown_source = "@startuml\nfoo bar\n@enduml\n";
        assert_eq!(
            detect_family_for_frontend(unknown_source, FrontendSelection::Auto)
                .expect("unknown source parses as unknown"),
            puml::DiagramFamily::Unknown
        );
        let unknown_render_err = render_svgs_for_frontend(unknown_source, FrontendSelection::Auto)
            .expect_err("unknown diagram must fail render");
        assert!(unknown_render_err.message.contains("E_FAMILY_UNKNOWN"));
        let unknown_compiled: Value =
            serde_json::from_str(&compile_json(unknown_source)).expect("json");
        assert_eq!(unknown_compiled["ok"], false);
        assert_eq!(unknown_compiled["family"], "unknown");
        assert_eq!(unknown_compiled["pageCount"], 0);
        assert_eq!(unknown_compiled["diagnostics"][0]["code"], "E_FAMILY_UNKNOWN");
    }

    #[test]
    fn specialized_edge_cases_align_all_wasm_entrypoints() {
        let crlf_uppercase = "@STARTLATEX Energy\r\n\\frac{a}{b}\r\n@ENDLATEX\r\n";
        assert_eq!(
            detect_family_for_frontend(crlf_uppercase, FrontendSelection::Auto)
                .expect("detect uppercase crlf latex"),
            puml::DiagramFamily::Math
        );
        let crlf_rendered = render_svgs_for_frontend(crlf_uppercase, FrontendSelection::Auto)
            .expect("render uppercase crlf latex");
        assert!(crlf_rendered[0].contains("Energy"));
        let crlf_compiled: Value =
            serde_json::from_str(&compile_json(crlf_uppercase)).expect("json");
        assert_eq!(crlf_compiled["ok"], true);
        assert_eq!(crlf_compiled["family"], "math");
        assert_eq!(
            crlf_compiled["pages"][0]["svg"].as_str().expect("svg"),
            crlf_rendered[0]
        );

        let commented =
            "' leading comment\n\" quoted note\n@startmath ' inline note\nE = mc^2\n@endmath ' done\n";
        assert_eq!(
            detect_family_for_frontend(commented, FrontendSelection::Auto)
                .expect("detect commented math"),
            puml::DiagramFamily::Math
        );
        let commented_rendered = render_svgs_for_frontend(commented, FrontendSelection::Auto)
            .expect("render commented math");
        assert!(!commented_rendered[0].contains("inline note"));
        let commented_compiled: Value =
            serde_json::from_str(&compile_json(commented)).expect("json");
        assert_eq!(commented_compiled["ok"], true);
        assert_eq!(commented_compiled["family"], "math");
        assert_eq!(
            commented_compiled["pages"][0]["svg"].as_str().expect("svg"),
            commented_rendered[0]
        );

        let ditaa_scaled = "@startditaa scale=2\n+---+\n| A |\n+---+\n@endditaa\n";
        assert_eq!(
            detect_family_for_frontend(ditaa_scaled, FrontendSelection::Auto)
                .expect("detect scaled ditaa"),
            puml::DiagramFamily::Ditaa
        );
        let ditaa_rendered = render_svgs_for_frontend(ditaa_scaled, FrontendSelection::Auto)
            .expect("render scaled ditaa");
        let ditaa_compiled: Value =
            serde_json::from_str(&compile_json(ditaa_scaled)).expect("json");
        assert_eq!(ditaa_compiled["ok"], true);
        assert_eq!(ditaa_compiled["family"], "ditaa");
        assert_eq!(
            ditaa_compiled["pages"][0]["svg"].as_str().expect("svg"),
            ditaa_rendered[0]
        );
        assert_eq!(
            ditaa_compiled["pages"][0]["artifact"]["dimensions"]["width"],
            132.0
        );

        let rejected_specialized_cases = [
            ("@startregex\n[A-Z]+\n@endregex\ngarbage_after_end\n", 4),
            (
                "@startmath\nE = mc^2\n@endmath\n@startuml\nAlice -> Bob\n@enduml\n",
                4,
            ),
            (
                "@startregex\n[A-Z]+\n@endregex\n@startregex\n[0-9]+\n@endregex\n",
                4,
            ),
            ("title Outer\n@startregex\n[A-Z]+\n@endregex\n", 1),
        ];

        for (source, expected_line) in rejected_specialized_cases {
            let detect_err = detect_family_for_frontend(source, FrontendSelection::Auto)
                .expect_err("unsupported specialized layout must fail detect_family");
            let render_err = render_svgs_for_frontend(source, FrontendSelection::Auto)
                .expect_err("unsupported specialized layout must fail render_svgs");
            let compiled: Value = serde_json::from_str(&compile_json(source)).expect("json");

            assert!(
                detect_err.message.contains("E_SPECIALIZED_UNSUPPORTED"),
                "expected E_SPECIALIZED_UNSUPPORTED in `{}`",
                detect_err.message
            );
            assert!(
                render_err.message.contains("E_SPECIALIZED_UNSUPPORTED"),
                "expected E_SPECIALIZED_UNSUPPORTED in `{}`",
                render_err.message
            );
            assert_eq!(compiled["ok"], false, "source: {source}");
            assert_eq!(compiled["family"], "unknown", "source: {source}");
            assert_eq!(compiled["pageCount"], 0, "source: {source}");
            assert_eq!(
                compiled["diagnostics"][0]["code"],
                "E_SPECIALIZED_UNSUPPORTED"
            );
            assert_eq!(compiled["diagnostics"][0]["line"], expected_line);
            assert_eq!(
                compiled["diagnostics"][0]["range"]["start"]["line"],
                expected_line
            );
        }

        let specialized_as_picouml = "@startregex\n[A-Z]+\n@endregex\n";
        let picouml_detect_err =
            detect_family_for_frontend(specialized_as_picouml, FrontendSelection::Picouml)
                .expect_err("picouml rejects @startregex");
        let picouml_render_err =
            render_svgs_for_frontend(specialized_as_picouml, FrontendSelection::Picouml)
                .expect_err("picouml rejects @startregex render");
        let picouml_render_json: Value = serde_json::from_str(&render_svgs_json_with_frontend(
            specialized_as_picouml,
            "picouml",
        ))
        .expect("json");
        let picouml_compiled: Value = serde_json::from_str(&compile_json_with_frontend(
            specialized_as_picouml,
            "picouml",
        ))
        .expect("json");
        assert!(picouml_detect_err
            .message
            .contains("E_PICOUML_FAMILY_UNSUPPORTED"));
        assert!(picouml_render_err
            .message
            .contains("E_PICOUML_FAMILY_UNSUPPORTED"));
        assert_eq!(
            picouml_render_json["error"]["code"],
            "E_PICOUML_FAMILY_UNSUPPORTED"
        );
        assert_eq!(picouml_compiled["ok"], false);
        assert_eq!(picouml_compiled["family"], "unknown");
        assert_eq!(
            picouml_compiled["diagnostics"][0]["code"],
            "E_PICOUML_FAMILY_UNSUPPORTED"
        );
        assert_eq!(picouml_compiled["diagnostics"][0]["line"], 1);
        assert_eq!(
            picouml_compiled["diagnostics"][0]["range"]["start"]["line"],
            1
        );

        let schema_error_responses = [
            compile_json("@startuml\nAlice ->\n@enduml\n"),
            compile_json("@startlatex\n@endlatex\n"),
            compile_json("@startlatex\nE = mc^2\n@endmath\n"),
            compile_json_with_frontend("@startuml\nA -> B\n@enduml\n", "bogus"),
        ];
        let required_keys = [
            "code",
            "severity",
            "category",
            "message",
            "file",
            "source",
            "includeStack",
            "span",
            "line",
            "column",
            "range",
        ];
        for raw_json in schema_error_responses {
            let parsed: Value = serde_json::from_str(&raw_json).expect("json");
            assert_eq!(parsed["ok"], false);
            let diag = parsed["diagnostics"][0]
                .as_object()
                .expect("diagnostic object");
            for key in required_keys {
                assert!(
                    diag.contains_key(key),
                    "missing diagnostic key `{key}` in {raw_json}"
                );
            }
        }
    }

    #[test]
    fn ordinary_sequence_and_non_plantuml_frontend_stay_aligned() {
        let sequence = "@startuml\nAlice -> Bob: hello\n@enduml\n";
        assert_eq!(
            detect_family_for_frontend(sequence, FrontendSelection::Auto)
                .expect("detect sequence"),
            puml::DiagramFamily::Sequence
        );
        let rendered =
            render_svgs_for_frontend(sequence, FrontendSelection::Auto).expect("render sequence");
        let compiled: Value = serde_json::from_str(&compile_json(sequence)).expect("json");
        assert_eq!(compiled["ok"], true);
        assert_eq!(compiled["family"], "sequence");
        assert_eq!(compiled["pageCount"], 1);
        assert_eq!(compiled["pages"][0]["svg"].as_str().expect("svg"), rendered[0]);
        assert!(compiled["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .is_empty());

        let invalid_sequence = "@startuml\nAlice ->\n@enduml\n";
        let detect_err = detect_family_for_frontend(invalid_sequence, FrontendSelection::Auto)
            .expect_err("invalid sequence fails detect");
        let render_err = render_svgs_for_frontend(invalid_sequence, FrontendSelection::Auto)
            .expect_err("invalid sequence fails render");
        let compiled_err: Value =
            serde_json::from_str(&compile_json(invalid_sequence)).expect("json");
        assert!(detect_err.message.contains("E_ARROW_INVALID"));
        assert!(render_err.message.contains("E_ARROW_INVALID"));
        assert_eq!(compiled_err["ok"], false);
        assert_eq!(compiled_err["family"], "unknown");
        assert_eq!(compiled_err["pageCount"], 0);
        assert_eq!(compiled_err["diagnostics"][0]["code"], "E_ARROW_INVALID");

        let specialized_as_mermaid = "@startregex\n[A-Z]+\n@endregex\n";
        let mermaid_detect_err =
            detect_family_for_frontend(specialized_as_mermaid, FrontendSelection::Mermaid)
                .expect_err("mermaid rejects @startregex");
        let mermaid_render_err =
            render_svgs_for_frontend(specialized_as_mermaid, FrontendSelection::Mermaid)
                .expect_err("mermaid rejects @startregex render");
        let mermaid_compiled: Value = serde_json::from_str(&compile_json_with_frontend(
            specialized_as_mermaid,
            "mermaid",
        ))
        .expect("json");
        assert!(mermaid_detect_err
            .message
            .contains("E_MERMAID_FAMILY_UNSUPPORTED"));
        assert!(mermaid_render_err
            .message
            .contains("E_MERMAID_FAMILY_UNSUPPORTED"));
        assert_eq!(mermaid_compiled["ok"], false);
        assert_eq!(mermaid_compiled["family"], "unknown");
        assert_eq!(mermaid_compiled["pageCount"], 0);
        assert_eq!(
            mermaid_compiled["diagnostics"][0]["code"],
            "E_MERMAID_FAMILY_UNSUPPORTED"
        );
    }

    #[test]
    fn multipage_and_timeline_families_align_detect_family_compile_json_and_render_svgs() {
        let multipage_class = "@startuml\nclass A\nnewpage\nclass B\n@enduml\n";
        assert_eq!(
            detect_family_for_frontend(multipage_class, FrontendSelection::Auto)
                .expect("detect multipage class"),
            puml::DiagramFamily::Class
        );
        let class_pages =
            render_svgs_for_frontend(multipage_class, FrontendSelection::Auto)
                .expect("render multipage class");
        assert_eq!(class_pages.len(), 2);
        let class_compiled: Value =
            serde_json::from_str(&compile_json(multipage_class)).expect("json");
        assert_eq!(class_compiled["ok"], true);
        assert_eq!(class_compiled["family"], "class");
        assert_eq!(class_compiled["pageCount"], 2);
        assert_eq!(
            class_compiled["pages"][0]["svg"].as_str().expect("svg"),
            class_pages[0]
        );
        assert_eq!(
            class_compiled["pages"][1]["svg"].as_str().expect("svg"),
            class_pages[1]
        );

        let timeline_cases = [
            (
                "@startgantt\n[Task] lasts 3 days\n@endgantt\n",
                puml::DiagramFamily::Gantt,
                "gantt",
                "Task",
            ),
            (
                "@startchronology\n2024-01-01 : Event\n@endchronology\n",
                puml::DiagramFamily::Chronology,
                "chronology",
                "Event",
            ),
        ];

        for (source, expected_family, expected_name, expected_label) in timeline_cases {
            assert_eq!(
                detect_family_for_frontend(source, FrontendSelection::Auto)
                    .expect("detect timeline family"),
                expected_family
            );
            let rendered = render_svgs_for_frontend(source, FrontendSelection::Auto)
                .expect("render timeline");
            assert_eq!(rendered.len(), 1);
            assert!(rendered[0].contains(expected_label));
            let compiled: Value = serde_json::from_str(&compile_json(source)).expect("json");
            assert_eq!(compiled["ok"], true);
            assert_eq!(compiled["family"], expected_name);
            assert_eq!(compiled["pageCount"], 1);
            assert!(compiled["diagnostics"]
                .as_array()
                .expect("diagnostics array")
                .is_empty());
            assert_eq!(
                compiled["pages"][0]["svg"].as_str().expect("svg"),
                rendered[0]
            );
        }
    }

    #[test]
    fn preprocessed_and_block_commented_specialized_inputs_preserve_alignment_and_spans() {
        let preproc_valid = "!define EXPR E = mc^2\n@startlatex\nEXPR\n@endlatex\n";
        assert_eq!(
            detect_family_for_frontend(preproc_valid, FrontendSelection::Auto)
                .expect("detect preprocessed latex"),
            puml::DiagramFamily::Math
        );
        let preproc_rendered = render_svgs_for_frontend(preproc_valid, FrontendSelection::Auto)
            .expect("render preprocessed latex");
        assert_eq!(preproc_rendered.len(), 1);
        let preproc_compiled: Value =
            serde_json::from_str(&compile_json(preproc_valid)).expect("json");
        assert_eq!(preproc_compiled["ok"], true);
        assert_eq!(preproc_compiled["family"], "math");
        assert_eq!(preproc_compiled["pageCount"], 1);
        assert_eq!(
            preproc_compiled["pages"][0]["svg"].as_str().expect("svg"),
            preproc_rendered[0]
        );

        let preproc_empty = "!define X 1\n@startlatex\n@endlatex\n";
        assert_eq!(
            detect_family_for_frontend(preproc_empty, FrontendSelection::Auto)
                .expect("detect empty preprocessed latex"),
            puml::DiagramFamily::Math
        );
        let empty_render_err = render_svgs_for_frontend(preproc_empty, FrontendSelection::Auto)
            .expect_err("empty preprocessed latex must fail");
        assert!(empty_render_err.message.contains("E_MATH_EMPTY"));
        assert!(empty_render_err
            .message
            .contains("@startlatex body is empty"));
        let empty_compiled: Value =
            serde_json::from_str(&compile_json(preproc_empty)).expect("json");
        assert_eq!(empty_compiled["ok"], false);
        assert_eq!(empty_compiled["family"], "math");
        assert_eq!(empty_compiled["diagnostics"][0]["code"], "E_MATH_EMPTY");
        assert_eq!(empty_compiled["diagnostics"][0]["line"], 2);
        assert_eq!(empty_compiled["diagnostics"][0]["column"], 1);

        let ambiguous_conditional =
            "!if 0\n@startlatex\nx\n@endlatex\n!endif\n@startlatex\n@endlatex\n";
        let ambiguous_compiled: Value =
            serde_json::from_str(&compile_json(ambiguous_conditional)).expect("json");
        assert_eq!(ambiguous_compiled["ok"], false);
        assert_eq!(ambiguous_compiled["family"], "math");
        assert_eq!(ambiguous_compiled["diagnostics"][0]["code"], "E_MATH_EMPTY");
        assert!(ambiguous_compiled["diagnostics"][0]["line"].is_null());

        for commented in [
            "/'\n@startregex\n'/\n@startregex\n[A-Z]+\n@endregex\n",
            "[/*\n@startregex\n*/]\n@startregex\n[A-Z]+\n@endregex\n",
        ] {
            let detect_err = detect_family_for_frontend(commented, FrontendSelection::Picouml)
                .expect_err("picouml rejects active @startregex after block comment");
            let render_err = render_svgs_for_frontend(commented, FrontendSelection::Picouml)
                .expect_err("picouml rejects active @startregex render after block comment");
            let compiled: Value =
                serde_json::from_str(&compile_json_with_frontend(commented, "picouml"))
                    .expect("json");
            assert!(detect_err.message.contains("E_PICOUML_FAMILY_UNSUPPORTED"));
            assert!(render_err.message.contains("E_PICOUML_FAMILY_UNSUPPORTED"));
            assert_eq!(compiled["ok"], false);
            assert_eq!(
                compiled["diagnostics"][0]["code"],
                "E_PICOUML_FAMILY_UNSUPPORTED"
            );
            assert_eq!(compiled["diagnostics"][0]["line"], 4);
            assert_eq!(compiled["diagnostics"][0]["column"], 1);
        }
    }

    #[test]
    fn multipage_family_warnings_and_unaligned_utf8_diagnostics_do_not_drop_or_panic() {
        let multipage_warnings =
            "@startuml\nclass A\nbad_one\nnewpage\nclass B\nbad_two\n@enduml\n";
        let compiled: Value =
            serde_json::from_str(&compile_json(multipage_warnings)).expect("json");
        assert_eq!(compiled["ok"], true);
        assert_eq!(compiled["family"], "class");
        assert_eq!(compiled["pageCount"], 2);
        let diags = compiled["diagnostics"].as_array().expect("diagnostics");
        assert_eq!(diags.len(), 2);
        assert!(diags
            .iter()
            .any(|d| d["message"].as_str().is_some_and(|m| m.contains("bad_one"))));
        assert!(diags
            .iter()
            .any(|d| d["message"].as_str().is_some_and(|m| m.contains("bad_two"))));

        let block_comment_utf8 = "/' a😀😀😀 '/\n@startuml\nAlice ->\n@enduml\n";
        let bc_render: Value =
            serde_json::from_str(&render_svgs_json(block_comment_utf8)).expect("render json");
        assert_eq!(bc_render["error"]["code"], "E_ARROW_INVALID");
        let bc_compile: Value =
            serde_json::from_str(&compile_json(block_comment_utf8)).expect("compile json");
        assert_eq!(bc_compile["ok"], false);
        assert_eq!(bc_compile["diagnostics"][0]["code"], "E_ARROW_INVALID");

        let crlf_utf8_err = "@startuml\r\nAlice -> Bob : a\r\nAlice -> Bob : b\r\nAlice -> Bob : 😀\r\nAlice ->\r\n@enduml\r\n";
        let crlf_render: Value =
            serde_json::from_str(&render_svgs_json(crlf_utf8_err)).expect("render json");
        assert_eq!(crlf_render["error"]["code"], "E_ARROW_INVALID");
        let crlf_compile: Value =
            serde_json::from_str(&compile_json(crlf_utf8_err)).expect("compile json");
        assert_eq!(crlf_compile["ok"], false);
        assert_eq!(crlf_compile["diagnostics"][0]["code"], "E_ARROW_INVALID");

        let crlf_mermaid_warn =
            "classDiagram\r\nclass A\r\nclass B\r\nclass 😀\r\nclick A\r\n";
        let mermaid_compile: Value = serde_json::from_str(&compile_json_with_frontend(
            crlf_mermaid_warn,
            "mermaid",
        ))
        .expect("mermaid json");
        assert_eq!(mermaid_compile["ok"], true);
        assert_eq!(mermaid_compile["family"], "class");
        assert_eq!(
            mermaid_compile["diagnostics"][0]["code"],
            "W_MERMAID_CLASS_DEFERRED"
        );
    }
}
