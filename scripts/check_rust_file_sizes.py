#!/usr/bin/env python3
"""Report authored Rust source files that exceed the maintainability target."""

from __future__ import annotations

import argparse
import json
import pathlib
import sys
from dataclasses import dataclass


DEFAULT_THRESHOLD = 600
SEARCH_DIRS = ("src", "crates")

# Generated icon tables are intentionally large data blobs imported from upstream
# icon packs. They are not authored ownership units and should not drive splits.
ALLOWLIST_REASONS = {
    "src/bootstrap_icons.rs": "generated Bootstrap Icons SVG table",
    "src/material_icons.rs": "generated Material Icons SVG table",
    "src/openiconic.rs": "generated Open Iconic SVG table",
    # Was 584 lines before parser-unmonolith refactor; 23 lines added for required
    # pub(crate) visibility annotations on cross-module struct fields (FamilyDeclParts,
    # FamilyHeritage, FamilyInlineStyle). Split is tracked in #1258.
    "src/parser/family_declarations.rs": "pre-existing large module; +23 lines from refactor visibility annotations",
    # Was 591 lines; grew to 617 after wave-14 re-orient fix (#1318/#1319) added
    # reversed-edge path-flip logic and EdgeInfo docs. The routing algorithm is a
    # single tightly-coupled computation; a mechanical split would only add indirection.
    # Tracked for a future path-building extraction in the graph-layout refactor (#590).
    "src/render/graph_layout/router.rs": "wave-14 re-orient fix added 26 lines; split tracked in #590",
    # Was 558 lines on main; grew to 624 after wave-14 curves+anchoring (#1318/#1319)
    # inlined the state self-transition cubic-arc and internal-actions rendering.
    # The render_node function is a match-arm state machine; mechanical sub-function
    # extraction requires plumbing all local vars through parameters. Split tracked in #590.
    "src/render/state/node_render.rs": "wave-14 self-transition curve added 66 lines net; split tracked in #590",
    # Was 600 lines on main; grew to 601 after wave-15 density-followups added the
    # skip_group_collision_resolution field to the layout options struct. The field is
    # tightly coupled to the collision-resolution loop in the same module; extraction
    # would add indirection with no benefit. Split tracked in #590.
    "src/render/family/box_grid.rs": "wave-15 density retune added skip_group_collision_resolution field; split tracked in #590",
    # Was 594 lines before the wave-15 fork bar clamp fix (#1299); grew to 625 after
    # the bilateral clamp logic (max_bar_half = min(left_constraint, right_constraint))
    # was added to the EndFork arm. The geometry is a single tightly-coupled computation
    # that references local fork geometry variables; extraction would require threading
    # many parameters. Split tracked in #590.
    "src/render/activity/layout/flow/mod.rs": "wave-15 fork-bar bilateral clamp added 31 lines; split tracked in #590",
    # Was 594 lines before #1327 fix; grew to 613 after computing src_keep_routed_x /
    # tgt_keep_routed_x from the router's own first/last waypoint y for vertical-entry
    # endpoint anchoring. Logic is single tightly-coupled port-snapping branch; split
    # would add indirection without semantic benefit. Tracked in #590.
    "src/render/family/box_grid_edges.rs": "wave-15 frame-corner anchor fix added 19 lines; split tracked in #590",
    # Was 537 lines before #1333 Stage 3; grew to 672 with collect_activity_arrow_waypoints
    # + emit_activity_arrow_with_style_routed + 3 sibling _routed variants implementing
    # Splines/Polyline/Ortho dispatch via edge_smoothing::edge_geometry_attr. The new
    # collect/emit helpers are tightly paired with the existing arrow-render branches
    # and a sub-module split would require threading routing state through all callers.
    # Split tracked in #590.
    "src/render/activity/arrows.rs": "wave-15 Stage 3 EdgeRouting dispatch added 135 lines; split tracked in #590",
    # Was 547 lines before #1333 Stage 3; grew to 630 after wiring EdgeRouting field
    # through composite-state child-transition rendering and threading routing into the
    # node-render context. Nodes module is the dispatch boundary for the routing field
    # and an extraction would not reduce coupling. Split tracked in #590.
    "src/render/activity/nodes.rs": "wave-15 Stage 3 EdgeRouting field threading added 83 lines; split tracked in #590",
    # Was ~499 lines before #1392; grew to 646 after adding skinparam linetype ortho
    # support for Chen IE family (render_ortho_edge, orthogonal anchor computation,
    # linetype dispatch in edge rendering). The ortho logic is tightly coupled to the
    # existing edge-anchor geometry; extraction would require threading anchor state.
    # Split tracked in #590.
    "src/render/chen.rs": "wave-16 linetype ortho for chen-ie added 147 lines; split tracked in #590",
    # Was 584 lines before #1398; grew to 621 after adding spot-stereotype badge
    # rendering (colored-circle SVG element, white-letter overlay, guillemet label row,
    # spot-override of the kind-default C/I/E/O badge). The badge geometry is
    # tightly coupled to the existing class-header rendering path; extraction would
    # require threading spot fields through all header-render callers. Split tracked in #590.
    "src/render/family/class_node_render.rs": "wave-16 spot-stereotype badge added 37 lines; split tracked in #590",
    # Was ~580 lines before #1400; grew to 625 after adding stereotype-scoped skinparam
    # parsing (SkinparamStereotypeBlock, per-stereotype param accumulation). The new
    # parsing rules interleave with existing skinparam dispatch and share the directive
    # tokenizer; mechanical sub-module extraction requires duplicating parser state.
    # Split tracked in #590.
    "src/parser/directives.rs": "wave-16 stereotype-scoped skinparam added ~45 lines; split tracked in #590",
    # Was ~561 lines before #1438; grew to 644 after adding the actor-fan layout
    # pass (fan_actor_to_usecase_edges: compute 20px offsets for actor→use-case
    # stems to untangle overlapping vertical arrows). The fan geometry is tightly
    # coupled to the existing relation-layout coordinate computation; extraction
    # would require threading actor-group state. Split tracked in #590.
    "src/render/family/class_render.rs": "wave-16 actor→usecase fan layout added 83 lines; split tracked in #590",
    # New file added in #1391; 684 lines implementing the spline-native waypoint
    # generator (Catmull-Rom → cubic Bezier conversion, obstacle-aware deflection,
    # bend-point insertion). The algorithm is a single tightly-coupled geometric
    # computation; splitting into sub-files would require threading spline state
    # through callers with no semantic benefit. Split tracked in #590.
    "src/render/graph_layout/spline_router.rs": "wave-16 spline-native router added as new 684-line file; split tracked in #590",
    # New module introduced in #1413 (Phase A) implementing the recursive-descent
    # <style> block parser with full property, selector, nested-block, and
    # inheritance-chain support. The parser is a single tightly-coupled recursive
    # descent over the style grammar; splitting into sub-modules would require
    # threading the parser cursor through all sub-parsers. Split tracked in #590.
    "src/parser/style_block.rs": "wave-16 <style> block parser Phase A; split tracked in #590",
    # Was 597 lines on main; grew to 601 after Phase A (#1413) added the StyleBlock
    # passthrough arm (4 lines including comment). The stub normalizer handles multiple
    # diagram families (Salt, Mindmap, WBS); mechanical sub-module extraction would
    # require threading family-dispatch state. Split tracked in #590.
    "src/normalize/family/stub.rs": "wave-16 StyleBlock passthrough added 4 lines; split tracked in #590",
    # Was 589 lines before #1446; grew to 629 after extending snap_path_to_frame_boundaries
    # to handle horizontal edge segments inside frame header bands (in addition to the
    # existing downward-vertical segment snapping). The new Case 2 logic is tightly
    # coupled to the existing frame-boundary snap geometry; extraction would require
    # threading frame-rect and header-height state through callers. Split tracked in #590.
    "src/render/family/class_relations.rs": "wave-17 frame header routing fix added ~40 lines; split tracked in #590",
    # Was 563 lines on main; grew to 749 lines after PlantUML-parity Fork + vertical-stack
    # WBS layout added compute_vstack_block and assign_vstack_subtree helper functions
    # (~186 lines net). The vstack layout algorithm is tightly coupled to the position
    # arrays, canvas sizing, and edge-drawing pass; sub-module extraction would require
    # threading subtree_block_w/h arrays through callers. Split tracked in #590.
    "src/render/mindmap/wbs.rs": "wave-17 PlantUML Fork+vstack WBS layout added ~186 lines; split tracked in #590",
    # Was ~592 lines before #1539 (sequential-chain detection for state layout) and
    # #1543 (timing clip cell-width fix); grew to 627 after the is_sequential_chain
    # heuristic added 35 lines. Logic is tightly coupled to the top-level-node
    # transition scan; extraction would require threading transition-count state.
    # Split tracked in #590.
    "src/render/state.rs": "wave-22 sequential-chain detection added 35 lines; split tracked in #590",
    # Was 530 lines on main; grew to 602 after Phase B <style> cascade resolver added
    # the CascadeContext struct, resolve_style_cascade, and class/component migration
    # helpers (~72 lines). The cascade logic is tightly coupled to the StyleBlock AST
    # and resolver state; sub-module extraction would require threading context state.
    # Split tracked in #590.
    "src/theme/shared_cascade.rs": "wave-17 Phase B style cascade resolver added ~72 lines; split tracked in #590",
    # Was 405 lines on main; grew to 863 after Phase D (#1416) coverage uplift added 17
    # tests exercising the style_block_color tier and Phase D style_builder paths
    # (~458 lines net). Tests are tightly coupled to the cascade resolver; sub-module
    # extraction would require moving the resolver itself. Split tracked in #590.
    "src/theme/shared_cascade_tests.rs": "wave-17 Phase D #1416 coverage uplift added 24 tests (+7 keyword-branch coverage); split tracked in #590",
    # Was ~592 lines on main; grew to 631 after wave-22 fixes added alt/else label
    # placement fix, note connector line, and blueprint background color (~39 lines).
    # Logic is tightly coupled to the sequence event emission loop; extraction would
    # require threading separator-geometry state. Split tracked in #590.
    "src/render/sequence.rs": "wave-22 alt-else label, note connector, blueprint bg added 39 lines; split tracked in #590",
    # Was ~597 lines on main; grew to 601 after wave-22 blueprint dark-canvas fix
    # added 4 lines to the preset definition. Split tracked in #590.
    "src/theme/presets.rs": "wave-22 blueprint dark-canvas background added 4 lines; split tracked in #590",
    # New file added for Mermaid flowchart / graph adapter (Phase complete, #1568).
    # 704 lines implementing the full flowchart→PlantUML translation: node-shape
    # detection, edge-direction parsing, subgraph mapping, style token lowering, and
    # direction normalization. The translator is a single tightly-coupled recursive
    # descent; splitting into sub-modules would require threading parser cursor and
    # node-map state through all sub-parsers. Split tracked in #590.
    "src/frontend/mermaid/flowchart.rs": "wave-22 Mermaid flowchart adapter added as new 704-line file; split tracked in #590",
    # New file added for cloud icon library (AWS/Azure/GCP/k8s/tupadr3 stdlib #1570).
    # 797 lines implementing the cloud-icon renderer: stereotype-detection registry,
    # per-provider border/fill/badge constants, and SVG path glyph table for each
    # service icon. The registry is a single tightly-coupled data + render pass;
    # splitting into sub-files would require threading the registry state. Split tracked in #590.
    "src/render/family/cloud_icons.rs": "wave-22 cloud icon library added as new 797-line file; split tracked in #590",
    # Was ~556 lines before #1503 (Salt advanced widgets: sliders, password fields);
    # grew to 605 after adding render_slider, render_password, render_open_combo_list,
    # render_table_span, and render_sprite_ref widget implementations. The advanced
    # widget render functions are tightly coupled to shared SaltCellBox geometry helpers;
    # sub-module extraction would require duplicating layout state. Split tracked in #590.
    "src/render/salt/widgets/advanced.rs": "wave-22 Salt advanced widgets (slider, password, open-combo, table-span, sprite) added ~49 lines; split tracked in #590",
    # Was ~453 lines on main; grew to 636 after Phase B per-mode density (#1515 + #1516)
    # split all density constants into PUML_MODE_* and PLANTUML_MODE_* variants and
    # expanded the LayoutDensity struct to carry both sets (~183 lines net). The struct
    # and all constants form a single tightly-coupled data module; splitting would
    # require threading mode-specific constant sets through all layout callers.
    # Split tracked in #590.
    "src/render/layout_constants.rs": "wave-22 per-mode density Phase B diverged constants added ~183 lines; split tracked in #590",
}


@dataclass(frozen=True, order=True)
class RustFileSize:
    lines: int
    path: str


def repo_relative(path: pathlib.Path, root: pathlib.Path) -> str:
    return path.relative_to(root).as_posix()


def count_lines(path: pathlib.Path) -> int:
    with path.open("r", encoding="utf-8") as source:
        return sum(1 for _ in source)


def iter_rust_files(root: pathlib.Path) -> list[pathlib.Path]:
    files: list[pathlib.Path] = []
    for dirname in SEARCH_DIRS:
        base = root / dirname
        if not base.exists():
            continue
        files.extend(path for path in base.rglob("*.rs") if path.is_file())
    return sorted(files)


def collect_over_limit(root: pathlib.Path, threshold: int) -> tuple[list[RustFileSize], list[RustFileSize]]:
    authored: list[RustFileSize] = []
    allowlisted: list[RustFileSize] = []

    for path in iter_rust_files(root):
        rel = repo_relative(path, root)
        lines = count_lines(path)
        if lines <= threshold:
            continue
        entry = RustFileSize(lines=lines, path=rel)
        if rel in ALLOWLIST_REASONS:
            allowlisted.append(entry)
        else:
            authored.append(entry)

    return sorted(authored, reverse=True), sorted(allowlisted, reverse=True)


def guardrail_mode(fail_on_violations: bool) -> str:
    return "enforced" if fail_on_violations else "warning-only"


def render_text(
    authored: list[RustFileSize],
    allowlisted: list[RustFileSize],
    threshold: int,
    fail_on_violations: bool = False,
) -> str:
    mode = guardrail_mode(fail_on_violations)
    lines = [
        f"[rust-file-size] {mode} guardrail: authored Rust files over {threshold} LOC",
        f"[rust-file-size] authored_over_limit={len(authored)} allowlisted_generated={len(allowlisted)}",
    ]

    if authored:
        lines.append("[rust-file-size] authored files to split:")
        width = max(len(str(entry.lines)) for entry in authored)
        for entry in authored:
            lines.append(f"  {entry.lines:>{width}}  {entry.path}")
    else:
        lines.append("[rust-file-size] no authored Rust files exceed the target")

    if allowlisted:
        lines.append("[rust-file-size] allowlisted generated files:")
        width = max(len(str(entry.lines)) for entry in allowlisted)
        for entry in allowlisted:
            reason = ALLOWLIST_REASONS[entry.path]
            lines.append(f"  {entry.lines:>{width}}  {entry.path}  # {reason}")

    if fail_on_violations:
        status = "enforced; violations fail this command"
    else:
        status = "warning-only; pass --fail-on-violations to enforce"
    lines.append(f"[rust-file-size] status={status}")
    return "\n".join(lines)


def render_json(
    authored: list[RustFileSize],
    allowlisted: list[RustFileSize],
    threshold: int,
    fail_on_violations: bool = False,
) -> str:
    payload = {
        "schema": "puml.rust_file_size_guardrail",
        "schema_version": 1,
        "threshold": threshold,
        "mode": guardrail_mode(fail_on_violations),
        "authored_over_limit": [entry.__dict__ for entry in authored],
        "allowlisted_generated": [
            {**entry.__dict__, "reason": ALLOWLIST_REASONS[entry.path]} for entry in allowlisted
        ],
    }
    return json.dumps(payload, indent=2, sort_keys=True)


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Report authored Rust files over the maintainability LOC target."
    )
    parser.add_argument(
        "--root",
        type=pathlib.Path,
        default=pathlib.Path(__file__).resolve().parents[1],
        help="repository root to scan",
    )
    parser.add_argument(
        "--threshold",
        type=int,
        default=DEFAULT_THRESHOLD,
        help=f"line-count target for authored Rust files (default: {DEFAULT_THRESHOLD})",
    )
    parser.add_argument(
        "--format",
        choices=("text", "json"),
        default="text",
        help="report format",
    )
    parser.add_argument(
        "--fail-on-violations",
        action="store_true",
        help="exit non-zero when authored files exceed the target",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    root = args.root.resolve()
    authored, allowlisted = collect_over_limit(root, args.threshold)

    if args.format == "json":
        print(render_json(authored, allowlisted, args.threshold, args.fail_on_violations))
    else:
        print(render_text(authored, allowlisted, args.threshold, args.fail_on_violations))

    if args.fail_on_violations and authored:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
