//! Specialized-family (`@startregex`, `@startebnf`, `@startmath`, `@startlatex`,
//! `@startditaa`) routing for one block, matching the CLI: preprocess first,
//! then hand the result to the specialized renderer.

use puml::render::RenderArtifact;
use puml::source::Span;
use puml::{Diagnostic, DiagramFamily, ParsePipelineOptions};

use crate::blocks::{self, BlockSlice};

/// A rendered specialized block.
pub(crate) struct Specialized {
    pub(crate) family: DiagramFamily,
    pub(crate) artifact: RenderArtifact,
}

/// Returns `None` when `block` is not a specialized diagram. Diagnostic spans
/// are expressed in the coordinates of the full source.
pub(crate) fn render_block(
    block: BlockSlice<'_>,
    options: &ParsePipelineOptions,
) -> Option<Result<Specialized, Diagnostic>> {
    if !puml::specialized::is_specialized_source(block.source) {
        return None;
    }
    let preprocessed = match puml::preprocess_with_pipeline_options(block.source, options) {
        Ok(preprocessed) => preprocessed,
        Err(diag) => return Some(Err(blocks::shift_diagnostic_span(diag, block.offset))),
    };
    let result = puml::specialized::try_render_specialized(&preprocessed)?;
    Some(match result {
        Ok(svg) => Ok(Specialized {
            family: family_of(block.source),
            artifact: RenderArtifact::svg_only(svg),
        }),
        Err(mut diag) => {
            diag.span = Some(span_in_block(block.source, &preprocessed, diag.span));
            Err(blocks::shift_diagnostic_span(diag, block.offset))
        }
    })
}

/// Model kind name reported by the compile DTO for a specialized family.
pub(crate) fn model_kind_name(family: DiagramFamily) -> &'static str {
    match family {
        DiagramFamily::Regex => "Regex",
        DiagramFamily::Ebnf => "Ebnf",
        DiagramFamily::Math => "Math",
        DiagramFamily::Ditaa => "Ditaa",
        _ => "Unknown",
    }
}

fn family_of(source: &str) -> DiagramFamily {
    let start = source
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match start.as_str() {
        "@startregex" => DiagramFamily::Regex,
        "@startebnf" => DiagramFamily::Ebnf,
        "@startmath" | "@startlatex" => DiagramFamily::Math,
        "@startditaa" => DiagramFamily::Ditaa,
        _ => DiagramFamily::Unknown,
    }
}

/// Renderer spans index the preprocessed text. Map them back by line when the
/// preprocessor kept the line structure; otherwise point at the `@start` line.
fn span_in_block(source: &str, preprocessed: &str, span: Option<Span>) -> Span {
    let line_index = span
        .filter(|_| source.lines().count() == preprocessed.lines().count())
        .and_then(|span| preprocessed.get(..span.start))
        .map_or(0, |head| head.matches('\n').count());
    let mut offset = 0;
    for (index, line) in source.split_inclusive('\n').enumerate() {
        if index == line_index {
            let start = offset + (line.len() - line.trim_start().len());
            return Span::new(start, start + line.trim().len());
        }
        offset += line.len();
    }
    Span::new(0, 0)
}
