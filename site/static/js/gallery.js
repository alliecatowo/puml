// Interactive gallery with persistent URL/history state, spotlight deep links,
// accessible keyboard/focus behavior, and grouped family navigation.

import { loadManifest, siteBaseUrl, assetUrl } from './manifest.js';
import {
  enrichManifest,
  displayTitleForContext,
  filterExamples,
  parseGalleryParams,
  buildGallerySearch,
  getQuickFamilies,
} from './gallery-data.js';

const SEARCH_URL_DEBOUNCE_MS = 150;

const state = {
  base: '/',
  manifest: null,
  enriched: null,
  family: 'all',
  query: '',
  open: null,
  notice: null,
  allFamiliesOpen: false,
  searchTimer: null,
};

function prefersReducedMotion() {
  return Boolean(
    window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches,
  );
}

function escapeHtml(s) {
  return String(s ?? '').replace(/[&<>"']/g, (c) => ({
    '&': '&amp;',
    '<': '&lt;',
    '>': '&gt;',
    '"': '&quot;',
    "'": '&#39;',
  }[c]));
}

function editorUrlFor(id) {
  return state.base.replace(/\/$/, '') + `/editor/?open=${encodeURIComponent(id)}`;
}

function getElements() {
  return {
    corpusMeta: document.getElementById('gallery-corpus-meta'),
    spotlight: document.getElementById('gallery-spotlight'),
    notice: document.getElementById('gallery-notice'),
    controls: document.getElementById('gallery-controls'),
    searchInput: document.getElementById('gallery-search'),
    clearSearchBtn: document.getElementById('gallery-clear-search'),
    familySelect: document.getElementById('gallery-family-select'),
    resetBtn: document.getElementById('gallery-reset'),
    chipsRail: document.getElementById('gallery-chips'),
    familiesToggle: document.getElementById('gallery-families-toggle'),
    allFamiliesPanel: document.getElementById('gallery-all-families'),
    count: document.getElementById('gallery-count'),
    grid: document.getElementById('gallery-grid'),
  };
}

function clearSearchTimer() {
  if (state.searchTimer !== null) {
    window.clearTimeout(state.searchTimer);
    state.searchTimer = null;
  }
}

function syncUrl(mode = 'replace') {
  clearSearchTimer();
  const nextSearch = buildGallerySearch({
    family: state.family,
    query: state.query,
    open: state.open,
  });
  const nextUrl = window.location.pathname + nextSearch + window.location.hash;
  const currentScrollY = Math.max(0, Math.round(window.scrollY || 0));

  try {
    if (mode === 'push' && nextSearch !== window.location.search) {
      // Save outgoing scroll position on the current history entry before pushing.
      const prevState =
        window.history.state && typeof window.history.state === 'object'
          ? { ...window.history.state, scrollY: currentScrollY }
          : { scrollY: currentScrollY };
      window.history.replaceState(prevState, '', window.location.href);
      window.history.pushState(
        { family: state.family, q: state.query, open: state.open, scrollY: 0 },
        '',
        nextUrl,
      );
    } else {
      window.history.replaceState(
        { family: state.family, q: state.query, open: state.open, scrollY: currentScrollY },
        '',
        nextUrl,
      );
    }
  } catch {
    // Ignore history API restrictions in sandboxed/opaque origins.
  }
}

function scheduleSearchUrlSync() {
  clearSearchTimer();
  state.searchTimer = window.setTimeout(() => {
    state.searchTimer = null;
    syncUrl('replace');
  }, SEARCH_URL_DEBOUNCE_MS);
}

function focusElementCleanly(el, { scrollIfNeeded = false } = {}) {
  if (!el || typeof el.focus !== 'function') return;
  el.focus({ preventScroll: true });
  if (scrollIfNeeded) {
    const rect = el.getBoundingClientRect();
    const outOfView = rect.top < 72 || rect.top > window.innerHeight * 0.55;
    if (outOfView) {
      el.scrollIntoView({
        behavior: prefersReducedMotion() ? 'auto' : 'smooth',
        block: 'start',
      });
    }
  }
}

function populateFamilySelect(els) {
  const select = els.familySelect;
  if (!select || !state.enriched) return;
  select.innerHTML = '';

  const allOpt = document.createElement('option');
  allOpt.value = 'all';
  allOpt.textContent = `All families (${state.enriched.totals.examples})`;
  select.appendChild(allOpt);

  for (const group of state.enriched.familyGroups) {
    const optgroup = document.createElement('optgroup');
    optgroup.label = group.name;
    for (const fam of group.families) {
      const opt = document.createElement('option');
      opt.value = fam.family;
      opt.textContent = `${fam.label} (${fam.count})`;
      optgroup.appendChild(opt);
    }
    select.appendChild(optgroup);
  }
}

function renderNotice(els) {
  const el = els.notice;
  if (!el) return;
  if (!state.notice) {
    el.hidden = true;
    el.innerHTML = '';
    return;
  }
  el.hidden = false;
  el.innerHTML = `
    <span>${escapeHtml(state.notice)}</span>
    <button type="button" class="gallery-btn gallery-btn-ghost" data-action="dismiss-notice">Dismiss</button>
  `;
  const dismissBtn = el.querySelector('[data-action="dismiss-notice"]');
  if (dismissBtn) {
    dismissBtn.addEventListener('click', () => {
      state.notice = null;
      renderNotice(els);
      focusElementCleanly(els.searchInput);
    });
  }
}

function renderSpotlight(els, { moveFocus = false } = {}) {
  const el = els.spotlight;
  if (!el || !state.enriched) return;

  if (!state.open) {
    el.hidden = true;
    el.innerHTML = '';
    return;
  }

  const item = state.enriched.examplesById.get(state.open);
  el.hidden = false;

  if (!item) {
    el.innerHTML = `
      <div class="gallery-spotlight-missing">
        <div>
          <h2 id="spotlight-heading">Diagram not found</h2>
          <p>Could not find <code>${escapeHtml(state.open)}</code> in the gallery index. Browse all ${state.enriched.totals.examples} examples below.</p>
        </div>
        <button type="button" class="gallery-btn" data-action="dismiss-spotlight">Dismiss</button>
      </div>
    `;
    const dismissBtn = el.querySelector('[data-action="dismiss-spotlight"]');
    if (dismissBtn) {
      dismissBtn.addEventListener('click', () => dismissSpotlight(els));
    }
    if (moveFocus) focusElementCleanly(el, { scrollIfNeeded: true });
    return;
  }

  const title = displayTitleForContext(item, { forceQualify: true });
  const famObj = state.enriched.familiesById.get(item.family);
  const famCount = famObj ? famObj.count : 0;
  const isScopedToFamily = state.family === item.family;
  const familyActionLabel = isScopedToFamily
    ? 'Show all families'
    : `Browse ${item.familyLabel} (${famCount})`;

  el.innerHTML = `
    <div class="gallery-spotlight-grid">
      <div class="gallery-spotlight-stage">
        <img loading="eager" alt="${escapeHtml(title)} diagram preview" src="${assetUrl(state.base, item.svgPath)}" />
      </div>
      <div class="gallery-spotlight-body">
        <div class="gallery-spotlight-eyebrow">
          <span class="gallery-spotlight-pill">Selected diagram</span>
          <span class="tag">${escapeHtml(item.familyLabel)}</span>
          <span class="gallery-spotlight-id">${escapeHtml(item.id)}</span>
          <span>${item.lineCount} lines</span>
        </div>
        <h2 id="spotlight-heading">${escapeHtml(title)}</h2>
        ${item.preview ? `<p class="gallery-spotlight-preview">${escapeHtml(item.preview)}</p>` : ''}
        <div class="gallery-spotlight-actions">
          <a class="gallery-btn gallery-btn-primary" data-action="open-studio" href="${editorUrlFor(item.id)}">Open in Studio &rarr;</a>
          <button type="button" class="gallery-btn" data-action="toggle-spotlight-family">${escapeHtml(familyActionLabel)}</button>
          <button type="button" class="gallery-btn gallery-btn-ghost" data-action="dismiss-spotlight">Dismiss</button>
        </div>
      </div>
    </div>
  `;

  const openStudioLink = el.querySelector('[data-action="open-studio"]');
  if (openStudioLink) {
    openStudioLink.addEventListener('pointerdown', () => syncUrl('replace'));
    openStudioLink.addEventListener('click', () => syncUrl('replace'));
    openStudioLink.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' || e.key === ' ') syncUrl('replace');
    });
  }

  const toggleFamilyBtn = el.querySelector('[data-action="toggle-spotlight-family"]');
  if (toggleFamilyBtn) {
    toggleFamilyBtn.addEventListener('click', () => {
      state.family = isScopedToFamily ? 'all' : item.family;
      state.notice = null;
      syncUrl('push');
      renderAll(els);
      const refreshedBtn = els.spotlight?.querySelector('[data-action="toggle-spotlight-family"]');
      focusElementCleanly(refreshedBtn || els.spotlight);
    });
  }

  const dismissBtn = el.querySelector('[data-action="dismiss-spotlight"]');
  if (dismissBtn) {
    dismissBtn.addEventListener('click', () => dismissSpotlight(els));
  }

  if (moveFocus) {
    focusElementCleanly(el, { scrollIfNeeded: true });
  }
}

function dismissSpotlight(els) {
  state.open = null;
  syncUrl('push');
  renderAll(els);
  focusElementCleanly(els.searchInput);
}

function createFamilyChip(familyId, label, count, onSelect) {
  const chip = document.createElement('button');
  const active = state.family === familyId;
  chip.type = 'button';
  chip.className = 'chip' + (active ? ' active' : '');
  chip.dataset.family = familyId;
  chip.setAttribute('aria-pressed', active ? 'true' : 'false');
  chip.innerHTML = `${escapeHtml(label)} <span class="chip-count">${count}</span>`;
  chip.addEventListener('click', () => onSelect(familyId));
  return chip;
}

function cssAttrEscape(value) {
  if (typeof CSS !== 'undefined' && typeof CSS.escape === 'function') {
    return CSS.escape(String(value ?? ''));
  }
  return String(value ?? '').replace(/["\\]/g, '\\$&');
}

function selectFamily(els, familyId, { closeDrawer = false, restoreFocus = null } = {}) {
  const nextFamily = familyId && state.enriched.familiesById.has(familyId) ? familyId : 'all';
  const changed = state.family !== nextFamily || state.open !== null;
  state.family = nextFamily;
  state.open = null;
  state.notice = null;
  if (closeDrawer) state.allFamiliesOpen = false;
  syncUrl(changed ? 'push' : 'replace');
  renderAll(els);

  if (restoreFocus === 'active-chip') {
    const activeChip = els.chipsRail?.querySelector(`.chip[data-family="${cssAttrEscape(state.family)}"]`);
    focusElementCleanly(activeChip || els.familiesToggle);
  } else if (restoreFocus) {
    focusElementCleanly(restoreFocus);
  }
}

function updateRailFade(rail) {
  if (!rail) return;
  const hasRight = rail.scrollLeft + rail.clientWidth < rail.scrollWidth - 4;
  rail.classList.toggle('has-overflow-right', hasRight);
}

function renderFamilyControls(els) {
  if (!state.enriched) return;

  if (els.familySelect) {
    els.familySelect.value = state.family;
  }

  if (els.clearSearchBtn) {
    els.clearSearchBtn.hidden = !state.query;
  }

  if (els.resetBtn) {
    els.resetBtn.hidden = state.family === 'all' && !state.query;
  }

  // Quick rail: All + curated popular families (+ currently active family if non-default).
  if (els.chipsRail) {
    els.chipsRail.innerHTML = '';
    els.chipsRail.appendChild(
      createFamilyChip('all', 'All', state.enriched.totals.examples, (fam) =>
        selectFamily(els, fam, { restoreFocus: 'active-chip' }),
      ),
    );
    const quick = getQuickFamilies(state.enriched, state.family);
    for (const fam of quick) {
      els.chipsRail.appendChild(
        createFamilyChip(fam.family, fam.label, fam.count, (id) =>
          selectFamily(els, id, { restoreFocus: 'active-chip' }),
        ),
      );
    }

    // Keep the active chip scrolled into view horizontally inside the rail without scrolling the page.
    const activeChip = els.chipsRail.querySelector('.chip.active');
    if (activeChip && els.chipsRail.scrollWidth > els.chipsRail.clientWidth) {
      const chipLeft = activeChip.offsetLeft;
      const chipRight = chipLeft + activeChip.offsetWidth;
      const viewLeft = els.chipsRail.scrollLeft;
      const viewRight = viewLeft + els.chipsRail.clientWidth - 28;
      if (chipLeft < viewLeft || chipRight > viewRight) {
        els.chipsRail.scrollLeft = Math.max(0, chipLeft - 8);
      }
    }
    updateRailFade(els.chipsRail);
  }

  if (els.familiesToggle) {
    const totalFamilies = state.enriched.families.length;
    els.familiesToggle.setAttribute('aria-expanded', state.allFamiliesOpen ? 'true' : 'false');
    els.familiesToggle.textContent = state.allFamiliesOpen
      ? 'Hide families'
      : `All ${totalFamilies} families`;
  }

  if (els.allFamiliesPanel) {
    els.allFamiliesPanel.hidden = !state.allFamiliesOpen;
    if (state.allFamiliesOpen) {
      els.allFamiliesPanel.innerHTML = '';
      for (const group of state.enriched.familyGroups) {
        const section = document.createElement('div');
        section.className = 'gallery-family-group';

        const heading = document.createElement('h2');
        heading.className = 'gallery-family-group-title';
        heading.textContent = group.name;
        section.appendChild(heading);

        const list = document.createElement('div');
        list.className = 'gallery-family-group-chips';
        list.setAttribute('role', 'group');
        list.setAttribute('aria-label', `${group.name} diagram families`);
        for (const fam of group.families) {
          list.appendChild(
            createFamilyChip(fam.family, fam.label, fam.count, (id) =>
              selectFamily(els, id, { closeDrawer: true, restoreFocus: 'active-chip' }),
            ),
          );
        }
        section.appendChild(list);
        els.allFamiliesPanel.appendChild(section);
      }
    }
  }
}

function renderGrid(els) {
  const { grid, count } = els;
  if (!grid || !state.enriched) return;

  const items = filterExamples(state.enriched, {
    family: state.family,
    query: state.query,
  });

  const activeFamilyObj = state.family !== 'all' ? state.enriched.familiesById.get(state.family) : null;
  const activeFamilyLabel = activeFamilyObj ? activeFamilyObj.label : state.family;

  if (count) {
    const noun = items.length === 1 ? 'example' : 'examples';
    if (state.family === 'all' && !state.query) {
      count.textContent = `${items.length.toLocaleString()} ${noun} across ${state.enriched.families.length} families`;
    } else {
      count.textContent =
        `${items.length.toLocaleString()} ${noun}` +
        (state.family !== 'all' ? ` in ${activeFamilyLabel}` : '') +
        (state.query ? ` matching “${state.query}”` : '');
    }
  }

  if (!items.length) {
    renderEmptyState(els, activeFamilyObj);
    return;
  }

  const fragment = document.createDocumentFragment();
  for (const item of items) {
    const card = document.createElement('a');
    const isSelected = state.open === item.id;
    const title = displayTitleForContext(item, { familyFilter: state.family });

    card.className = 'card' + (isSelected ? ' is-selected' : '');
    card.dataset.cardId = item.id;
    card.href = editorUrlFor(item.id);
    card.setAttribute('aria-label', `Open ${title} (${item.familyLabel}, ${item.lineCount} lines) in Studio editor`);
    if (isSelected) {
      card.setAttribute('aria-current', 'true');
    }

    card.innerHTML = `
      ${isSelected ? '<span class="gallery-card-selected-badge">Selected</span>' : ''}
      <div class="thumb">
        <img loading="lazy" alt="" src="${assetUrl(state.base, item.svgPath)}" />
      </div>
      <div class="meta">
        <span class="title">${escapeHtml(title)}</span>
        <span class="sub">
          <span class="tag">${escapeHtml(item.familyLabel)}</span>
          <span>${item.lineCount} lines</span>
        </span>
        ${item.preview ? `<span class="preview">${escapeHtml(item.preview)}</span>` : ''}
      </div>
    `;

    fragment.appendChild(card);
  }

  grid.innerHTML = '';
  grid.appendChild(fragment);
}

function renderEmptyState(els, activeFamilyObj) {
  const { grid } = els;
  if (!grid || !state.enriched) return;

  const hasFamily = state.family !== 'all';
  const hasQuery = Boolean(state.query);
  const familyLabel = activeFamilyObj ? activeFamilyObj.label : state.family;
  const familyCount = activeFamilyObj ? activeFamilyObj.count : 0;

  const crossFamilyMatches =
    hasFamily && hasQuery
      ? filterExamples(state.enriched, { family: 'all', query: state.query }).length
      : 0;

  let heading = 'No matching diagrams';
  let body = 'Try a broader search term or reset your active filters.';

  if (hasFamily && hasQuery) {
    heading = `No ${familyLabel} examples match “${state.query}”`;
    body =
      crossFamilyMatches > 0
        ? `${crossFamilyMatches} matching ${crossFamilyMatches === 1 ? 'example exists' : 'examples exist'} across other families.`
        : `No diagrams in ${familyLabel} or other families matched this query.`;
  } else if (hasQuery) {
    heading = `No examples match “${state.query}”`;
    body = 'Try searching by diagram family (such as sequence, class, gantt, or c4) or syntax keywords.';
  } else if (hasFamily) {
    heading = `No examples in ${familyLabel}`;
  }

  const actions = [];
  if (hasFamily && hasQuery && crossFamilyMatches > 0) {
    actions.push(
      `<button type="button" class="gallery-btn gallery-btn-primary" data-empty-action="all-families">Search all families (${crossFamilyMatches})</button>`,
    );
  }
  if (hasQuery) {
    const clearLabel = hasFamily ? `Show all ${familyLabel} (${familyCount})` : 'Clear search';
    actions.push(
      `<button type="button" class="gallery-btn${crossFamilyMatches > 0 ? '' : ' gallery-btn-primary'}" data-empty-action="clear-search">${escapeHtml(clearLabel)}</button>`,
    );
  }
  if (hasFamily) {
    actions.push(
      `<button type="button" class="gallery-btn gallery-btn-ghost" data-empty-action="reset-all">Reset all filters</button>`,
    );
  }

  grid.innerHTML = `
    <div class="gallery-empty" role="region" aria-label="No matching diagrams">
      <h2>${escapeHtml(heading)}</h2>
      <p>${escapeHtml(body)}</p>
      <div class="gallery-empty-actions">${actions.join('')}</div>
    </div>
  `;

  const allFamBtn = grid.querySelector('[data-empty-action="all-families"]');
  if (allFamBtn) {
    allFamBtn.addEventListener('click', () => {
      state.family = 'all';
      state.open = null;
      syncUrl('push');
      renderAll(els);
      const firstCard = els.grid?.querySelector('a.card');
      focusElementCleanly(firstCard || els.searchInput);
    });
  }

  const clearBtn = grid.querySelector('[data-empty-action="clear-search"]');
  if (clearBtn) {
    clearBtn.addEventListener('click', () => {
      state.query = '';
      state.open = null;
      if (els.searchInput) els.searchInput.value = '';
      syncUrl('push');
      renderAll(els);
      focusElementCleanly(els.searchInput);
    });
  }

  const resetBtn = grid.querySelector('[data-empty-action="reset-all"]');
  if (resetBtn) {
    resetBtn.addEventListener('click', () => resetAllFilters(els));
  }
}

function resetAllFilters(els) {
  state.family = 'all';
  state.query = '';
  state.open = null;
  state.notice = null;
  if (els.searchInput) els.searchInput.value = '';
  syncUrl('push');
  renderAll(els);
  focusElementCleanly(els.searchInput);
}

function renderAll(els, { focusSpotlight = false } = {}) {
  renderNotice(els);
  renderSpotlight(els, { moveFocus: focusSpotlight });
  renderFamilyControls(els);
  renderGrid(els);
}

function applyUrlState(els, { focusSpotlight = false, restoreScroll = false } = {}) {
  clearSearchTimer();
  const parsed = parseGalleryParams(window.location.search, state.enriched.familiesById);
  state.family = parsed.family;
  state.query = parsed.query;
  state.open = parsed.open;
  state.notice = parsed.unknownFamily
    ? `Unknown family “${parsed.unknownFamily}” — showing all diagrams.`
    : null;

  if (els.searchInput) {
    els.searchInput.value = state.query;
  }

  if (parsed.unknownFamily) {
    syncUrl('replace');
  }

  renderAll(els, { focusSpotlight: focusSpotlight && Boolean(state.open) });

  if (restoreScroll && !state.open) {
    const savedY = window.history.state?.scrollY;
    if (typeof savedY === 'number' && savedY > 0) {
      window.scrollTo({ top: savedY, behavior: 'auto' });
    }
  }
}

function wireEvents(els) {
  if (els.controls) {
    els.controls.addEventListener('submit', (e) => {
      e.preventDefault();
      syncUrl('replace');
    });
  }

  if (els.searchInput) {
    els.searchInput.addEventListener('input', (e) => {
      const hadOpen = Boolean(state.open);
      state.query = e.target.value.trim();
      if (hadOpen) state.open = null;
      renderAll(els);
      if (hadOpen) {
        syncUrl('push');
      } else {
        scheduleSearchUrlSync();
      }
    });

    els.searchInput.addEventListener('change', () => {
      syncUrl('replace');
    });

    els.searchInput.addEventListener('blur', () => {
      if (state.searchTimer !== null) syncUrl('replace');
    });

    els.searchInput.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && els.searchInput.value) {
        e.preventDefault();
        els.searchInput.value = '';
        state.query = '';
        syncUrl('replace');
        renderAll(els);
      }
    });
  }

  if (els.clearSearchBtn) {
    els.clearSearchBtn.addEventListener('click', () => {
      if (els.searchInput) els.searchInput.value = '';
      state.query = '';
      syncUrl('push');
      renderAll(els);
      focusElementCleanly(els.searchInput);
    });
  }

  if (els.familySelect) {
    els.familySelect.addEventListener('change', (e) => {
      selectFamily(els, e.target.value);
    });
  }

  if (els.resetBtn) {
    els.resetBtn.addEventListener('click', () => resetAllFilters(els));
  }

  if (els.familiesToggle) {
    els.familiesToggle.addEventListener('click', () => {
      state.allFamiliesOpen = !state.allFamiliesOpen;
      renderFamilyControls(els);
    });
  }

  if (els.allFamiliesPanel) {
    els.allFamiliesPanel.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && state.allFamiliesOpen) {
        e.preventDefault();
        state.allFamiliesOpen = false;
        renderFamilyControls(els);
        focusElementCleanly(els.familiesToggle);
      }
    });
  }

  // Synchronously persist query, family, and scroll position before leaving for Studio.
  if (els.grid) {
    const flushOnCardActivate = (e) => {
      if (e.target && e.target.closest('a.card')) {
        syncUrl('replace');
      }
    };
    els.grid.addEventListener('pointerdown', flushOnCardActivate);
    els.grid.addEventListener('click', flushOnCardActivate);
    els.grid.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && e.target && e.target.closest('a.card')) {
        syncUrl('replace');
      }
    });
  }

  if (els.chipsRail) {
    els.chipsRail.addEventListener('scroll', () => updateRailFade(els.chipsRail), { passive: true });
    window.addEventListener('resize', () => updateRailFade(els.chipsRail), { passive: true });
  }

  window.addEventListener('pagehide', () => {
    syncUrl('replace');
  });

  window.addEventListener('popstate', () => {
    applyUrlState(els, { focusSpotlight: true, restoreScroll: true });
  });

  window.addEventListener('pageshow', (e) => {
    if (e.persisted && state.enriched) {
      const expectedSearch = buildGallerySearch({
        family: state.family,
        query: state.query,
        open: state.open,
      });
      const inputMatches = !els.searchInput || els.searchInput.value.trim() === state.query;
      if (window.location.search !== expectedSearch || !inputMatches) {
        applyUrlState(els, { focusSpotlight: false, restoreScroll: false });
      }
    }
  });
}

async function init() {
  const els = getElements();
  state.base = siteBaseUrl();

  try {
    state.manifest = await loadManifest(state.base);
  } catch (e) {
    if (els.count) els.count.textContent = 'Could not load gallery manifest.';
    if (els.grid) {
      els.grid.innerHTML = `<div class="gallery-empty"><h2>Failed to load gallery</h2><p>${escapeHtml(e.message)}</p></div>`;
    }
    return;
  }

  state.enriched = enrichManifest(state.manifest);

  if (els.corpusMeta) {
    els.corpusMeta.textContent = `${state.enriched.totals.examples.toLocaleString()} diagrams · ${state.enriched.families.length} families`;
  }

  populateFamilySelect(els);
  wireEvents(els);
  applyUrlState(els, { focusSpotlight: true, restoreScroll: true });
}

init();
