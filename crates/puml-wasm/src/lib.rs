//! In-browser puml renderer. Exposes `render_svg` / `render_svgs` to JS via
//! wasm-bindgen so the studio editor can render diagrams without a backend.

mod blocks;
#[cfg(test)]
mod tests;

use puml::ast::DiagramKind;
use puml::diagnostic::{
    diagnostic_category, diagnostic_code, normalized_warnings, offset_to_line_col, Severity,
};
use puml::language_service::{language_service_surface_json, semantic_tokens, SemanticTokenKind};
use puml::{
    normalize_family, parse_with_pipeline_options, parse_with_pipeline_result_options,
    render_artifact_pages_from_model, Diagnostic, FrontendSelection, ParsePipelineOptions,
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
#[wasm_bindgen]
pub fn compile_json(source: &str) -> String {
    compile_json_for_frontend(source, FrontendSelection::Auto)
}

/// JSON-encoded Studio compile DTO using an explicit frontend/dialect hint.
#[wasm_bindgen]
pub fn compile_json_with_frontend(source: &str, frontend: &str) -> String {
    let frontend = match frontend_selection_from_hint(frontend) {
        Ok(frontend) => frontend,
        Err(diag) => {
            return serde_json::json!({
                "schema": "puml.compile",
                "schemaVersion": 1,
                "ok": false,
                "family": "unknown",
                "pages": [],
                "diagnostics": [diag.to_json_with_source(source)],
                "semanticTokens": semantic_tokens_json(source),
                "languageService": language_service_surface_json(),
            })
            .to_string();
        }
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
            "error": diag.to_json_with_source(source),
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
                "error": diag.to_json_with_source(source),
            })
            .to_string();
        }
    };
    match render_svgs_for_frontend(source, frontend) {
        Ok(pages) => serde_json::json!({ "ok": pages }).to_string(),
        Err(diag) => serde_json::json!({
            "error": diag.to_json_with_source(source),
        })
        .to_string(),
    }
}

/// Detect the diagram family of the source (sequence, class, state, ...).
/// Returns the family identifier from [`puml::DiagramFamily::as_str`], or an
/// error if the source fails to parse.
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
    let block_slices = blocks::split_blocks_for_frontend(source, frontend)?;
    let options = wasm_parse_options(frontend);
    let mut artifacts = Vec::new();
    for block in block_slices {
        artifacts.extend(render_block_artifacts(block, frontend, &options)?);
    }
    Ok(artifacts)
}

fn render_block_artifacts(
    block: blocks::BlockSlice<'_>,
    frontend: FrontendSelection,
    options: &ParsePipelineOptions,
) -> Result<Vec<puml::render::RenderArtifact>, Diagnostic> {
    if matches!(
        frontend,
        FrontendSelection::Auto | FrontendSelection::Plantuml
    ) {
        if let Some(result) = puml::specialized::try_render_specialized(block.source) {
            return result
                .map(|svg| vec![puml::render::RenderArtifact::svg_only(svg)])
                .map_err(|diag| blocks::shift_diagnostic_span(diag, block.offset));
        }
    }

    let document = parse_with_pipeline_options(block.source, options)
        .map_err(|diag| blocks::shift_diagnostic_span(diag, block.offset))?;
    let model = normalize_family(document)
        .map_err(|diag| blocks::shift_diagnostic_span(diag, block.offset))?;
    Ok(render_artifact_pages_from_model(&model))
}

fn compile_json_for_frontend(source: &str, frontend: FrontendSelection) -> String {
    let options = wasm_parse_options(frontend);
    let block_slices = match blocks::split_blocks_for_frontend(source, frontend) {
        Ok(slices) => slices,
        Err(diag) => {
            return compile_error_json(source, vec![diagnostic_to_language_json(source, &diag)]);
        }
    };

    let mut all_pages = Vec::new();
    let mut all_diagnostics = Vec::new();
    let mut primary_summary: Option<(String, serde_json::Value, serde_json::Value)> = None;

    for block in block_slices {
        let parsed = match parse_with_pipeline_result_options(block.source, &options) {
            Ok(parsed) => parsed,
            Err(diag) => {
                let shifted = blocks::shift_diagnostic_span(diag, block.offset);
                all_diagnostics.push(diagnostic_to_language_json(source, &shifted));
                return compile_error_json(source, all_diagnostics);
            }
        };
        for diag in &parsed.diagnostics {
            let shifted = blocks::shift_diagnostic_span(diag.clone(), block.offset);
            all_diagnostics.push(diagnostic_to_language_json(source, &shifted));
        }
        let model = match normalize_family(parsed.document) {
            Ok(model) => model,
            Err(diag) => {
                let shifted = blocks::shift_diagnostic_span(diag, block.offset);
                all_diagnostics.push(diagnostic_to_language_json(source, &shifted));
                return compile_error_json(source, all_diagnostics);
            }
        };
        for warning in normalized_warnings(&model) {
            let shifted = blocks::shift_diagnostic_span(warning.clone(), block.offset);
            all_diagnostics.push(diagnostic_to_language_json(source, &shifted));
        }
        let artifacts = render_artifact_pages_from_model(&model);
        let pages = puml::output::render_output_pages_from_artifacts(
            &model,
            &artifacts,
            puml::output::OutputFormat::Svg,
            None,
        );
        if primary_summary.is_none() {
            let model_summary = puml::normalized_model_summary_to_json(&model);
            let family = model_summary["kind"]
                .as_str()
                .unwrap_or("unknown")
                .to_ascii_lowercase();
            let scene_summary = puml::normalized_artifact_scene_summary_to_json(&model, &artifacts);
            primary_summary = Some((family, model_summary, scene_summary));
        }
        all_pages.extend(pages);
    }

    let (family, model_summary, scene_summary) = primary_summary.unwrap_or_else(|| {
        (
            "unknown".to_string(),
            serde_json::Value::Null,
            serde_json::Value::Null,
        )
    });
    serde_json::json!({
        "schema": "puml.compile",
        "schemaVersion": 1,
        "ok": true,
        "family": family,
        "pageCount": all_pages.len(),
        "pages": all_pages.iter().enumerate().map(|(index, page)| {
            serde_json::json!({
                "index": index,
                "format": "svg",
                "mediaType": "image/svg+xml",
                "svg": page.content,
                "artifact": page.artifact.map(artifact_json),
            })
        }).collect::<Vec<_>>(),
        "model": model_summary,
        "scene": scene_summary,
        "diagnostics": all_diagnostics,
        "semanticTokens": semantic_tokens_json(source),
        "languageService": language_service_surface_json(),
    })
    .to_string()
}

fn compile_error_json(source: &str, diagnostics: Vec<serde_json::Value>) -> String {
    serde_json::json!({
        "schema": "puml.compile",
        "schemaVersion": 1,
        "ok": false,
        "family": "unknown",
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
        "sceneAvailability": match metadata.scene_availability {
            puml::render_core::SceneAvailability::TypedScene => "TypedScene",
            puml::render_core::SceneAvailability::NotMigrated => "NotMigrated",
            puml::render_core::SceneAvailability::Unsupported => "Unsupported",
        },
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

fn detect_family_for_frontend(
    source: &str,
    frontend: FrontendSelection,
) -> Result<puml::DiagramFamily, Diagnostic> {
    let block_slices = blocks::split_blocks_for_frontend(source, frontend)?;
    let first = block_slices
        .first()
        .copied()
        .unwrap_or(blocks::BlockSlice { source, offset: 0 });
    let document = parse_with_pipeline_options(first.source, &wasm_parse_options(frontend))
        .map_err(|diag| blocks::shift_diagnostic_span(diag, first.offset))?;
    Ok(match document.kind {
        DiagramKind::Sequence => puml::DiagramFamily::Sequence,
        DiagramKind::Class => puml::DiagramFamily::Class,
        DiagramKind::State => puml::DiagramFamily::State,
        DiagramKind::Activity => puml::DiagramFamily::Activity,
        DiagramKind::Timing => puml::DiagramFamily::Timing,
        DiagramKind::Component => puml::DiagramFamily::Component,
        DiagramKind::Deployment => puml::DiagramFamily::Deployment,
        DiagramKind::UseCase => puml::DiagramFamily::UseCase,
        DiagramKind::Object => puml::DiagramFamily::Object,
        DiagramKind::Salt => puml::DiagramFamily::Salt,
        DiagramKind::MindMap => puml::DiagramFamily::MindMap,
        DiagramKind::Wbs => puml::DiagramFamily::Wbs,
        DiagramKind::Gantt => puml::DiagramFamily::Gantt,
        DiagramKind::Chronology => puml::DiagramFamily::Chronology,
        DiagramKind::Json => puml::DiagramFamily::Json,
        DiagramKind::Yaml => puml::DiagramFamily::Yaml,
        DiagramKind::Nwdiag => puml::DiagramFamily::Nwdiag,
        DiagramKind::Archimate => puml::DiagramFamily::Archimate,
        DiagramKind::Regex => puml::DiagramFamily::Regex,
        DiagramKind::Ebnf => puml::DiagramFamily::Ebnf,
        DiagramKind::Math => puml::DiagramFamily::Math,
        DiagramKind::Sdl => puml::DiagramFamily::Sdl,
        DiagramKind::Ditaa => puml::DiagramFamily::Ditaa,
        DiagramKind::Chart => puml::DiagramFamily::Chart,
        DiagramKind::Stdlib => puml::DiagramFamily::Stdlib,
        DiagramKind::Chen => puml::DiagramFamily::Chen,
        DiagramKind::Board => puml::DiagramFamily::Board,
        DiagramKind::Files => puml::DiagramFamily::Files,
        DiagramKind::Wire => puml::DiagramFamily::Wire,
        DiagramKind::Unknown => puml::DiagramFamily::Unknown,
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

fn diagnostic_to_language_json(source: &str, diagnostic: &Diagnostic) -> serde_json::Value {
    let range = diagnostic.source.as_ref().map_or_else(
        || {
            diagnostic.span.map(|span| {
                let (start_line, start_col) = offset_to_line_col(source, span.start);
                let (end_line, end_col) = offset_to_line_col(source, span.end.max(span.start + 1));
                serde_json::json!({
                    "start": {
                        "line": start_line,
                        "column": start_col,
                    },
                    "end": {
                        "line": end_line,
                        "column": end_col,
                    },
                })
            })
        },
        |origin| {
            Some(serde_json::json!({
                "start": {
                    "line": origin.line,
                    "column": origin.column,
                },
                "end": {
                    "line": origin.line,
                    "column": origin.column + origin.span.len().max(1),
                },
            }))
        },
    );

    serde_json::json!({
        "code": diagnostic_code(&diagnostic.message),
        "severity": severity_name(diagnostic.severity),
        "category": diagnostic_category(&diagnostic.message, diagnostic.severity).as_str(),
        "message": diagnostic.message,
        "file": diagnostic.source.as_ref().and_then(|s| s.file.clone()),
        "source": diagnostic.source.as_ref().and_then(|s| s.source_name.clone()),
        "includeStack": diagnostic
            .source
            .as_ref()
            .map(|s| s.include_stack.clone())
            .unwrap_or_default(),
        "span": diagnostic.span.map(|span| serde_json::json!({
            "start": span.start,
            "end": span.end,
        })),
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
