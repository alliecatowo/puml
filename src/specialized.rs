mod blocks;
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
#[cfg(test)]
mod tests;

use crate::diagnostic::Diagnostic;

use ditaa::render_ditaa;
use ebnf::render_ebnf;
use math::{render_latex, render_math};
use regex::render_regex;

pub(crate) use ditaa::render_ditaa_from_parts;
pub(crate) use math::render_math_from_parts;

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

    /// Math and LaTeX are one block kind to the parser, so either closes the other.
    fn alias(self) -> Option<Self> {
        match self {
            Self::Math => Some(Self::Latex),
            Self::Latex => Some(Self::Math),
            _ => None,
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

use blocks::{detect_specialized_start, extract_single_specialized_block};
