"""The SVG metrics used by the full PlantUML oracle."""

from __future__ import annotations

from dataclasses import dataclass
from decimal import Decimal, InvalidOperation
from pathlib import Path
import re
import xml.etree.ElementTree as ET


STRUCTURAL_TAGS = {"rect", "text", "line", "polygon", "circle", "path"}
HEX_COLOR = re.compile(r"#[0-9a-f]{3,8}", re.IGNORECASE)
ZERO_OFFSET = re.compile(r"[+-]?(?:0+(?:\.0*)?|\.0+)(?:[a-z]+|%)?", re.IGNORECASE)
XML_DECLARATION = re.compile(rb"<\?xml\s[^?]*\?>")


@dataclass
class Metrics:
    elements: int
    viewbox: tuple[Decimal, Decimal]
    labels: set[str]
    colors: set[str]


def tag_name(node: ET.Element) -> str:
    return node.tag.rsplit("}", 1)[-1].lower()


def visible_labels(text: ET.Element) -> set[str]:
    # A line may be a separate <text> in one renderer and a positioned
    # <tspan> in the other. Inline styling spans stay in the same text run.
    lines: list[list[str]] = [[]]
    y = text.get("y")

    def collect(node: ET.Element) -> None:
        nonlocal y
        if node.text:
            lines[-1].append(node.text)
        for child in node:
            tag = tag_name(child)
            if tag == "tspan":
                next_y = child.get("y")
                dy = child.get("dy")
                moves_line = child.get("x") is not None and dy and not ZERO_OFFSET.fullmatch(dy.strip())
                if (next_y is not None and next_y != y) or moves_line:
                    lines.append([])
                    y = next_y
            if tag not in {"title", "desc", "metadata"}:
                collect(child)
            if child.tail:
                lines[-1].append(child.tail)

    collect(text)
    return {label for line in lines if (label := " ".join("".join(line).split()))}


def svg_roots(data: bytes) -> list[ET.Element]:
    try:
        return [ET.fromstring(data)]
    except ET.ParseError:
        # PlantUML's pipe mode can concatenate independently declared SVGs.
        payload = XML_DECLARATION.sub(b"", data)
        document = ET.fromstring(b"<documents>" + payload + b"</documents>")
        if (document.text or "").strip() or any((node.tail or "").strip() for node in document):
            raise ValueError("unexpected text outside SVG documents")
        return list(document)


def read_svg(path: Path) -> Metrics | None:
    try:
        roots = svg_roots(path.read_bytes())
        if not roots or any(tag_name(root) != "svg" for root in roots):
            return None

        width = height = Decimal(0)
        viewbox = roots[0].get("viewBox")
        if viewbox is not None:
            x, y, width, height = map(Decimal, re.split(r"[\s,]+", viewbox.strip()))
            if not (
                x.is_finite()
                and y.is_finite()
                and width.is_finite()
                and height.is_finite()
                and width >= 0
                and height >= 0
            ):
                return None
    except (ET.ParseError, InvalidOperation, ValueError):
        return None

    elements = 0
    labels = set()
    colors = set()
    for root in roots:
        for node in root.iter():
            tag = tag_name(node)
            if tag in STRUCTURAL_TAGS:
                elements += 1
            if tag == "text":
                labels.update(visible_labels(node))
            for attr, value in node.attrib.items():
                if attr.lower() in {"fill", "stroke"} and HEX_COLOR.fullmatch(value):
                    colors.add(value.lower())
    return Metrics(elements, (width, height), labels, colors)


def percent_drift(ours: int | Decimal, reference: int | Decimal) -> int:
    if not reference:
        return 100 if ours else 0
    return int(abs(ours - reference) * 100 // reference)


def compare(ours: Metrics | None, reference: Metrics | None) -> tuple[str, dict]:
    if ours is None and reference is None:
        return "both-fail", {}
    if reference is None:
        return "puml-only", {"our_elem_count": ours.elements}
    if ours is None:
        return "jar-only", {"ref_elem_count": reference.elements}

    element_drift = percent_drift(ours.elements, reference.elements)
    width_drift, height_drift = (
        percent_drift(a, b) for a, b in zip(ours.viewbox, reference.viewbox)
    )
    text_match = ours.labels == reference.labels
    color_match = ours.colors == reference.colors
    category = "match" if max(element_drift, width_drift, height_drift) <= 10 and text_match and color_match else "drift"
    return category, {
        "elem_count": {"ours": ours.elements, "ref": reference.elements, "drift_pct": element_drift},
        "viewbox": {
            "ours": " ".join(map(str, ours.viewbox)),
            "ref": " ".join(map(str, reference.viewbox)),
            "w_drift_pct": width_drift,
            "h_drift_pct": height_drift,
        },
        "text_set": {"match": text_match},
        "color_set": {"match": color_match},
    }
