use super::types::{
    CompatMode, DiagramFamily, FrontendSelection, ParsePipelineOptions, ParsePipelineResult,
    PreprocessPipelineResult,
};
use crate::ast::{self, Document};
use crate::diagnostic::Diagnostic;
use crate::frontend;
use crate::model::{NormalizedDocument, SequenceDocument};
use crate::{normalize as normalize_mod, parser, registry};

pub fn parse(source: &str) -> Result<Document, Diagnostic> {
    parse_with_pipeline_options(source, &ParsePipelineOptions::default())
}

pub fn parse_with_pipeline_options(
    source: &str,
    options: &ParsePipelineOptions,
) -> Result<Document, Diagnostic> {
    parse_with_pipeline_result_options(source, options).map(|result| result.document)
}

pub fn parse_with_pipeline_result_options(
    source: &str,
    options: &ParsePipelineOptions,
) -> Result<ParsePipelineResult, Diagnostic> {
    parse_with_frontend_map(source, options).map(|(result, _)| result)
}

/// Retain the adapter map for compile clients that expose source locations.
pub(super) fn parse_with_frontend_map(
    source: &str,
    options: &ParsePipelineOptions,
) -> Result<(ParsePipelineResult, Option<crate::SourceMap>), Diagnostic> {
    let parser_options = interpret_parser_contract(options)?;
    let adapted = match resolve_frontend_selection(source, options.frontend) {
        FrontendSelection::Auto | FrontendSelection::Plantuml => {
            let document = parser::parse_with_options(source, &parser_options)?;
            return Ok((
                ParsePipelineResult {
                    document,
                    diagnostics: Vec::new(),
                },
                None,
            ));
        }
        FrontendSelection::Mermaid => frontend::mermaid::adapt(source)?,
        FrontendSelection::Picouml => {
            let picouml_source = source.strip_prefix('\u{feff}').unwrap_or(source);
            frontend::picouml::adapt(picouml_source)?
        }
    };
    let document = parser::parse_with_options(&adapted.source, &parser_options)
        .map_err(|diagnostic| adapted.source_map.map_diagnostic(diagnostic))?;
    Ok((
        ParsePipelineResult {
            document,
            diagnostics: adapted.diagnostics,
        },
        Some(adapted.source_map),
    ))
}

pub fn preprocess_with_pipeline_options(
    source: &str,
    options: &ParsePipelineOptions,
) -> Result<String, Diagnostic> {
    preprocess_with_pipeline_result_options(source, options).map(|result| result.source)
}

pub fn preprocess_with_pipeline_result_options(
    source: &str,
    options: &ParsePipelineOptions,
) -> Result<PreprocessPipelineResult, Diagnostic> {
    let parser_options = interpret_parser_contract(options)?;

    match resolve_frontend_selection(source, options.frontend) {
        FrontendSelection::Auto | FrontendSelection::Plantuml => Ok(PreprocessPipelineResult {
            source: parser::preprocess_with_options(source, &parser_options)?,
            diagnostics: Vec::new(),
        }),
        FrontendSelection::Mermaid => {
            let adapted = frontend::mermaid::adapt(source)?;
            let frontend::FrontendResult {
                source: adapted_source,
                source_map,
                diagnostics,
            } = adapted;
            let source = parser::preprocess_with_options(&adapted_source, &parser_options)
                .map_err(|diagnostic| source_map.map_diagnostic(diagnostic))?;
            Ok(PreprocessPipelineResult {
                source,
                diagnostics,
            })
        }
        FrontendSelection::Picouml => {
            let picouml_source = source.strip_prefix('\u{feff}').unwrap_or(source);
            let adapted = frontend::picouml::adapt(picouml_source)?;
            let frontend::FrontendResult {
                source: adapted_source,
                source_map,
                diagnostics,
            } = adapted;
            let source = parser::preprocess_with_options(&adapted_source, &parser_options)
                .map_err(|diagnostic| source_map.map_diagnostic(diagnostic))?;
            Ok(PreprocessPipelineResult {
                source,
                diagnostics,
            })
        }
    }
}

fn interpret_parser_contract(
    options: &ParsePipelineOptions,
) -> Result<parser::ParseOptions, Diagnostic> {
    let include_root = match options.compat {
        CompatMode::Strict => options.include_root.clone(),
        CompatMode::Extended => options.include_root.clone(),
    };
    Ok(parser::ParseOptions {
        include_root,
        allow_url_includes: options.allow_url_includes,
        inject_vars: options.inject_vars.clone(),
    })
}

pub fn normalize(document: Document) -> Result<SequenceDocument, Diagnostic> {
    normalize_mod::normalize(document)
}

pub fn normalize_family(document: Document) -> Result<NormalizedDocument, Diagnostic> {
    normalize_mod::normalize_family(document)
}

pub fn detect_diagram_family(source: &str) -> Result<DiagramFamily, Diagnostic> {
    let document = parse(source)?;
    Ok(map_ast_kind_to_family(document.kind))
}

pub(super) fn map_ast_kind_to_family(kind: ast::DiagramKind) -> DiagramFamily {
    registry::diagram_family_for_ast(kind)
}

fn resolve_frontend_selection(source: &str, requested: FrontendSelection) -> FrontendSelection {
    match requested {
        FrontendSelection::Auto if has_picouml_start_marker(source) => FrontendSelection::Picouml,
        other => other,
    }
}

fn has_picouml_start_marker(source: &str) -> bool {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut in_puml_block_comment = false;
    let mut in_pico_block_comment = false;

    for raw_line in source.lines() {
        let mut rest = raw_line;
        loop {
            if in_puml_block_comment {
                let Some(end) = rest.find("'/") else {
                    rest = "";
                    break;
                };
                rest = &rest[end + "'/".len()..];
                in_puml_block_comment = false;
                continue;
            }
            if in_pico_block_comment {
                let Some(end) = rest.find("*/]") else {
                    rest = "";
                    break;
                };
                rest = &rest[end + "*/]".len()..];
                in_pico_block_comment = false;
                continue;
            }
            rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix("/'") {
                in_puml_block_comment = true;
                rest = after;
                continue;
            }
            if let Some(after) = rest.strip_prefix("[/*") {
                in_pico_block_comment = true;
                rest = after;
                continue;
            }
            break;
        }

        let cleaned = strip_inline_plantuml_comment(rest).trim();
        if cleaned.is_empty() {
            continue;
        }
        return matches_start_marker(cleaned, "@startpicouml");
    }
    false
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

fn matches_start_marker(line: &str, marker: &str) -> bool {
    let Some(prefix) = line.get(..marker.len()) else {
        return false;
    };
    if !prefix.eq_ignore_ascii_case(marker) {
        return false;
    }
    let rest = &line[marker.len()..];
    rest.is_empty() || rest.starts_with(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::{
        parse_with_pipeline_options, preprocess_with_pipeline_options, CompatMode,
        FrontendSelection, ParsePipelineOptions,
    };
    use crate::ast::DiagramKind;

    #[test]
    fn extended_mode_without_include_root_does_not_fallback_to_cwd_in_library_api() {
        let options = ParsePipelineOptions {
            frontend: FrontendSelection::Auto,
            compat: CompatMode::Extended,
            include_root: None,
            ..ParsePipelineOptions::default()
        };
        let err = parse_with_pipeline_options("!include __puml_missing__.puml\n", &options)
            .expect_err("expected include-root diagnostic");
        assert!(
            err.message.contains("E_INCLUDE_ROOT_REQUIRED"),
            "unexpected error: {}",
            err.message
        );
    }

    #[test]
    fn auto_frontend_routes_startpicouml_to_picouml_adapter() {
        let src =
            "@startpicouml\nAlice -> Bob: Hello PicoUML\nBob --> Alice: Hi Pico\n@endpicouml\n";
        let options = ParsePipelineOptions::default();

        let doc = parse_with_pipeline_options(src, &options)
            .expect("canonical @startpicouml should parse under Auto");
        assert_eq!(doc.kind, DiagramKind::Sequence);

        let preprocessed = preprocess_with_pipeline_options(src, &options)
            .expect("canonical @startpicouml should preprocess under Auto");
        assert!(preprocessed.contains("@startuml"));
        assert!(preprocessed.contains("@enduml"));
    }

    #[test]
    fn auto_frontend_ignores_picouml_marker_text_inside_plantuml_body_and_respects_explicit_plantuml(
    ) {
        let plantuml_with_note =
            "@startuml\nAlice -> Bob: ok\nnote right\n  @startpicouml\nend note\n@enduml\n";
        let doc = parse_with_pipeline_options(plantuml_with_note, &ParsePipelineOptions::default())
            .expect("plantuml diagram mentioning @startpicouml in note should stay plantuml");
        assert_eq!(doc.kind, DiagramKind::Sequence);

        let explicit_plantuml = ParsePipelineOptions {
            frontend: FrontendSelection::Plantuml,
            ..ParsePipelineOptions::default()
        };
        let picouml_shorthand = "@startpicouml\nAlice => Bob : sync\n@endpicouml\n";
        let preprocessed = preprocess_with_pipeline_options(picouml_shorthand, &explicit_plantuml)
            .expect("explicit plantuml preprocess should not rewrite picouml markers");
        assert!(preprocessed.contains("@startpicouml"));
    }

    #[test]
    fn auto_frontend_surfaces_mixed_picouml_marker_error() {
        let err = parse_with_pipeline_options(
            "@startpicouml\nAlice -> Bob: mixed\n@enduml\n",
            &ParsePipelineOptions::default(),
        )
        .expect_err("mixed @startpicouml/@enduml should error under Auto");
        assert!(
            err.message.contains("E_PICOUML_MARKER_MIXED"),
            "unexpected error: {}",
            err.message
        );
    }
}
