// Homepage: populate stat strip, hero preview, featured gallery, and hero code highlight.

import { loadManifest, siteBaseUrl, assetUrl } from './manifest.js';
import { highlightPumlToHtml, PUML_HIGHLIGHT_LANGS } from './puml-tokens.js';
import { FEATURED_IDS, enrichManifest, displayTitleForContext } from './gallery-data.js';

// Apply syntax highlighting to every <code class="language-*"> inside the hero
// preview block.  This mirrors the `applySyntaxHighlighting` guard used in
// inline-fence-preview.js but targets the hero element directly so we don't
// need to widen the fence hydration selector.
function highlightHeroCode() {
  document.querySelectorAll('.hero-preview pre > code').forEach((codeEl) => {
    if (codeEl.dataset.pumlHighlighted === 'true') return;
    const lang = [...codeEl.classList]
      .find((c) => c.startsWith('language-'))
      ?.slice('language-'.length)
      .toLowerCase();
    if (!lang || !PUML_HIGHLIGHT_LANGS.has(lang)) return;
    codeEl.innerHTML = highlightPumlToHtml(codeEl.textContent || '');
    codeEl.dataset.pumlHighlighted = 'true';
  });
}

async function init() {
  const base = siteBaseUrl();
  let manifest;
  try {
    manifest = await loadManifest(base);
  } catch (e) {
    console.error('home: failed to load manifest', e);
    return;
  }

  const enriched = enrichManifest(manifest);

  // Stat strip.
  for (const el of document.querySelectorAll('[data-stat]')) {
    const key = el.dataset.stat;
    if (key === 'examples') el.textContent = enriched.totals.examples.toLocaleString();
    if (key === 'families') el.textContent = enriched.totals.families.toLocaleString();
  }

  // Hero preview — inline the sequence/01_basic SVG.
  const heroRender = document.querySelector('[data-hero-render]');
  if (heroRender) {
    const hero = enriched.examplesById.get('sequence/01_basic') || enriched.examples[0];
    if (hero) {
      try {
        const svgRes = await fetch(assetUrl(base, hero.svgPath));
        if (svgRes.ok) {
          heroRender.innerHTML = await svgRes.text();
        }
      } catch (e) {
        console.warn('home: hero render fetch failed', e);
      }
    }
  }

  // Featured gallery row.
  const grid = document.querySelector('[data-featured-gallery]');
  if (grid) {
    grid.innerHTML = '';
    const picks = [];
    for (const id of FEATURED_IDS) {
      const item = enriched.examplesById.get(id);
      if (item) {
        picks.push(item);
      } else {
        console.warn(`home: featured diagram not found in manifest: ${id}`);
      }
    }
    if (!picks.length) {
      grid.innerHTML = '<div class="empty">No examples available.</div>';
      return;
    }
    for (const item of picks) {
      const title = displayTitleForContext(item, { forceQualify: true });
      const card = document.createElement('a');
      card.className = 'card';
      card.dataset.cardId = item.id;
      card.href = base.replace(/\/$/, '') + `/gallery/?open=${encodeURIComponent(item.id)}`;
      card.setAttribute('aria-label', `View ${title} in gallery`);
      card.innerHTML = `
        <div class="thumb"><img loading="lazy" alt="" src="${assetUrl(base, item.svgPath)}" /></div>
        <div class="meta">
          <span class="title">${escapeHtml(title)}</span>
          <span class="sub"><span class="tag">${escapeHtml(item.familyLabel)}</span></span>
          ${item.preview ? `<span class="preview">${escapeHtml(item.preview)}</span>` : ''}
        </div>`;
      grid.appendChild(card);
    }
  }
}

function escapeHtml(s) {
  return String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
}

// Highlight hero code immediately (no manifest needed — it's static HTML).
if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', highlightHeroCode, { once: true });
} else {
  highlightHeroCode();
}

init();
