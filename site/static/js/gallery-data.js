// Shared pure helpers for Gallery and Homepage featured diagrams.
// Keeps family labels, disambiguated titles, URL state, and search behavior
// consistent without altering scripts/build-site.mjs manifest generation.

export const FEATURED_IDS = [
  'sequence/01_basic',
  'class/01_basic',
  'state/01_basic',
  'activity_new/01_basic',
  'usecase/01_basic',
  'component/01_basic',
  'mindmap/01_basic',
  'gantt/01_basic',
  'chart/01_bar',
];

export const FAMILY_GROUP_ORDER = [
  'Core UML',
  'Behavior & Flow',
  'Architecture & Cloud',
  'Planning & Trees',
  'Data & Grammars',
  'UI & Hardware',
  'Styling & Tooling',
  'Other',
];

export const QUICK_FAMILY_IDS = [
  'sequence',
  'class',
  'activity',
  'state',
  'component',
  'c4',
  'gantt',
  'timing',
  'deployment',
  'usecase',
  'mindmap',
  'chart',
];

export const FAMILY_META = {
  activity: { label: 'Activity', group: 'Behavior & Flow', aliases: ['flowchart', 'workflow'] },
  activity_new: { label: 'Activity (New)', group: 'Behavior & Flow', aliases: ['new syntax', 'activity new'] },
  activity_old: { label: 'Activity (Legacy)', group: 'Behavior & Flow', aliases: ['legacy', 'activity old'] },
  archimate: { label: 'ArchiMate', group: 'Architecture & Cloud', aliases: ['enterprise', 'architecture'] },
  board: { label: 'Board', group: 'Planning & Trees', aliases: ['kanban', 'columns'] },
  c4: { label: 'C4', group: 'Architecture & Cloud', aliases: ['c4model', 'architecture'] },
  chart: { label: 'Chart', group: 'Data & Grammars', aliases: ['bar', 'line', 'pie', 'plot'] },
  chen: { label: 'Chen ER', group: 'Data & Grammars', aliases: ['er', 'erd', 'entity relationship'] },
  chronology: { label: 'Chronology', group: 'Planning & Trees', aliases: ['timeline', 'history'] },
  class: { label: 'Class', group: 'Core UML', aliases: ['uml', 'oop'] },
  'cloud-aws': { label: 'AWS', group: 'Architecture & Cloud', aliases: ['cloud', 'amazon', 'cloud-aws'] },
  'cloud-azure': { label: 'Azure', group: 'Architecture & Cloud', aliases: ['cloud', 'microsoft', 'cloud-azure'] },
  'cloud-gcp': { label: 'GCP', group: 'Architecture & Cloud', aliases: ['cloud', 'google', 'cloud-gcp'] },
  'cloud-k8s': { label: 'Kubernetes', group: 'Architecture & Cloud', aliases: ['cloud', 'k8s', 'cloud-k8s'] },
  component: { label: 'Component', group: 'Core UML', aliases: ['uml', 'interface'] },
  creole: { label: 'Creole Markup', group: 'Styling & Tooling', aliases: ['markup', 'formatting', 'rich text'] },
  deployment: { label: 'Deployment', group: 'Core UML', aliases: ['nodes', 'infrastructure'] },
  ditaa: { label: 'Ditaa', group: 'UI & Hardware', aliases: ['ascii'] },
  ebnf: { label: 'EBNF', group: 'Data & Grammars', aliases: ['grammar', 'railroad'] },
  files: { label: 'Files', group: 'Planning & Trees', aliases: ['tree', 'directory', 'repo'] },
  gantt: { label: 'Gantt', group: 'Planning & Trees', aliases: ['schedule', 'roadmap', 'milestones'] },
  json: { label: 'JSON', group: 'Data & Grammars', aliases: ['data'] },
  math: { label: 'Math', group: 'Data & Grammars', aliases: ['latex', 'tex', 'equation'] },
  mermaid: { label: 'Mermaid', group: 'Core UML', aliases: ['dialect', 'frontend'] },
  mindmap: { label: 'Mindmap', group: 'Planning & Trees', aliases: ['tree', 'outline'] },
  nwdiag: { label: 'Network', group: 'Architecture & Cloud', aliases: ['nwdiag', 'topology'] },
  object: { label: 'Object', group: 'Core UML', aliases: ['instance', 'uml'] },
  preprocessor: { label: 'Preprocessor', group: 'Styling & Tooling', aliases: ['macros', 'include', 'define'] },
  regex: { label: 'Regex', group: 'Data & Grammars', aliases: ['railroad', 'pattern'] },
  salt: { label: 'Salt (UI)', group: 'UI & Hardware', aliases: ['wireframe', 'gui', 'ui'] },
  sdl: { label: 'SDL', group: 'Behavior & Flow', aliases: ['flowchart', 'process'] },
  sequence: { label: 'Sequence', group: 'Core UML', aliases: ['uml', 'messages', 'actors'] },
  skinparams: { label: 'Skinparams', group: 'Styling & Tooling', aliases: ['skinparam', 'styling'] },
  sprites: { label: 'Sprites', group: 'Styling & Tooling', aliases: ['icons', 'openiconic'] },
  state: { label: 'State', group: 'Behavior & Flow', aliases: ['fsm', 'statechart'] },
  stdlib: { label: 'Stdlib', group: 'Styling & Tooling', aliases: ['icons', 'library'] },
  themes: { label: 'Themes', group: 'Styling & Tooling', aliases: ['palette', 'theme'] },
  timing: { label: 'Timing', group: 'Behavior & Flow', aliases: ['waveform', 'signals'] },
  usecase: { label: 'Use Case', group: 'Core UML', aliases: ['uml', 'actors'] },
  wbs: { label: 'WBS', group: 'Planning & Trees', aliases: ['work breakdown', 'hierarchy'] },
  wire: { label: 'Wire', group: 'UI & Hardware', aliases: ['hardware', 'harness', 'wiring'] },
  yaml: { label: 'YAML', group: 'Data & Grammars', aliases: ['data', 'config'] },
};

const TITLE_REPLACEMENTS = [
  [/\bEer\b/g, 'EER'],
  [/\bUml2\b/g, 'UML2'],
  [/\bUml\b/g, 'UML'],
  [/\bSaas\b/g, 'SaaS'],
  [/\bAws\b/g, 'AWS'],
  [/\bGcp\b/g, 'GCP'],
  [/\bK8s\b/g, 'K8s'],
  [/\bUi\b/g, 'UI'],
  [/\bApi\b/g, 'API'],
  [/\bSql\b/g, 'SQL'],
  [/\bJson\b/g, 'JSON'],
  [/\bYaml\b/g, 'YAML'],
  [/\bSvg\b/g, 'SVG'],
  [/\bCss\b/g, 'CSS'],
  [/\bEbnf\b/g, 'EBNF'],
  [/\bWbs\b/g, 'WBS'],
  [/\bSdl\b/g, 'SDL'],
  [/\bOpeniconic\b/g, 'OpenIconic'],
  [/\bListsprites OpenIconic\b/g, 'Listsprites (OpenIconic)'],
  [/\bEcommerce\b/g, 'E-Commerce'],
  [/\bChapter(\d+)\b/g, 'Chapter $1'],
];

const GENERIC_TITLES = new Set([
  'Basic',
  'Overview',
  'Nested',
  'Simple',
  'Complex',
  'Mixed',
  'Colored',
  'Minimal',
  'Combined',
  'Bar',
  'Line',
  'Pie',
  'Object',
  'Array',
  'Mapping',
  'Sequence',
  'Nodes',
  'Cloud',
  'Layered',
  'Dated',
  'Plain',
  'Context',
  'Components',
]);

export function formatFamilyLabel(family, rawLabel = '') {
  const meta = FAMILY_META[family];
  if (meta) return meta.label;
  if (rawLabel && rawLabel !== family) return rawLabel;
  return String(family || '')
    .replace(/[_-]+/g, ' ')
    .replace(/\b\w/g, (ch) => ch.toUpperCase())
    .trim() || String(family || '');
}

export function getFamilyGroup(family) {
  return FAMILY_META[family]?.group || 'Other';
}

export function normalizeExampleTitle(rawTitle, stem = '') {
  let out = String(rawTitle || '').trim();
  if (!out) {
    out = String(stem || '')
      .replace(/^\d+[_-]?/, '')
      .replace(/[_-]+/g, ' ')
      .replace(/\b\w/g, (ch) => ch.toUpperCase())
      .trim() || String(stem || '');
  }
  for (const [pattern, replacement] of TITLE_REPLACEMENTS) {
    out = out.replace(pattern, replacement);
  }
  return out;
}

function numericPrefix(stem) {
  const match = String(stem || '').match(/^(\d+)[_-]/);
  return match ? match[1] : null;
}

export function enrichManifest(manifest) {
  const rawFamilies = Array.isArray(manifest?.families) ? manifest.families : [];
  const rawExamples = Array.isArray(manifest?.examples) ? manifest.examples : [];

  const families = rawFamilies.map((f) => {
    const label = formatFamilyLabel(f.family, f.label);
    const group = getFamilyGroup(f.family);
    const aliases = FAMILY_META[f.family]?.aliases || [];
    return {
      ...f,
      rawLabel: f.label,
      label,
      group,
      aliases,
    };
  });

  const familiesById = new Map(families.map((f) => [f.family, f]));

  const familyTitleCounts = new Map();
  const baseNormalized = rawExamples.map((it) => {
    const cleanTitle = normalizeExampleTitle(it.title, it.name);
    const pairKey = `${it.family}::${cleanTitle}`;
    familyTitleCounts.set(pairKey, (familyTitleCounts.get(pairKey) || 0) + 1);
    return { it, cleanTitle, pairKey };
  });

  // Resolve same-family collisions deterministically (e.g. class/06_abstract_interface & class/13_abstract_interface).
  const crossTitleCounts = new Map();
  const withShortTitle = baseNormalized.map(({ it, cleanTitle, pairKey }) => {
    let shortTitle = cleanTitle;
    if ((familyTitleCounts.get(pairKey) || 0) > 1) {
      const prefix = numericPrefix(it.name);
      shortTitle = prefix ? `${cleanTitle} (#${prefix})` : `${cleanTitle} (${it.name})`;
    }
    crossTitleCounts.set(shortTitle, (crossTitleCounts.get(shortTitle) || 0) + 1);
    return { it, shortTitle };
  });

  const examples = withShortTitle.map(({ it, shortTitle }) => {
    const id = `${it.family}/${it.name}`;
    const fam = familiesById.get(it.family);
    const displayFamilyLabel = fam ? fam.label : formatFamilyLabel(it.family, it.familyLabel);
    const familyGroup = fam ? fam.group : getFamilyGroup(it.family);
    const aliases = fam ? fam.aliases : [];
    const qualifiedTitle = `${displayFamilyLabel}: ${shortTitle}`;
    const crossCount = crossTitleCounts.get(shortTitle) || 0;
    const isGeneric = GENERIC_TITLES.has(shortTitle);
    const needsQualification = crossCount > 1 || isGeneric;
    const searchText = [
      id,
      it.family,
      it.familyLabel,
      displayFamilyLabel,
      familyGroup,
      ...aliases,
      it.name,
      it.title,
      shortTitle,
      qualifiedTitle,
      it.preview || '',
    ]
      .filter(Boolean)
      .join(' ')
      .toLowerCase();

    return {
      ...it,
      id,
      rawFamilyLabel: it.familyLabel,
      familyLabel: displayFamilyLabel,
      familyGroup,
      shortTitle,
      qualifiedTitle,
      needsQualification,
      isGeneric,
      searchText,
    };
  });

  const examplesById = new Map(examples.map((ex) => [ex.id, ex]));

  const groupBuckets = new Map(FAMILY_GROUP_ORDER.map((g) => [g, []]));
  for (const fam of families) {
    const bucket = groupBuckets.get(fam.group) || groupBuckets.get('Other');
    bucket.push(fam);
  }
  const familyGroups = FAMILY_GROUP_ORDER
    .map((name) => ({
      name,
      families: (groupBuckets.get(name) || []).slice().sort((a, b) => a.label.localeCompare(b.label)),
    }))
    .filter((g) => g.families.length > 0);

  return {
    totals: manifest?.totals || { examples: examples.length, families: families.length },
    families,
    familiesById,
    familyGroups,
    examples,
    examplesById,
  };
}

export function displayTitleForContext(example, { familyFilter = 'all', forceQualify = false } = {}) {
  if (!example) return '';
  if (forceQualify || example.shortTitle === 'Basic') {
    return example.qualifiedTitle;
  }
  if (familyFilter === 'all') {
    return example.needsQualification ? example.qualifiedTitle : example.shortTitle;
  }
  return example.shortTitle;
}

export function filterExamples(enriched, { family = 'all', query = '' } = {}) {
  const normalizedQuery = String(query || '').trim().toLowerCase();
  const tokens = normalizedQuery ? normalizedQuery.split(/\s+/).filter(Boolean) : [];
  return enriched.examples.filter((item) => {
    if (family !== 'all' && item.family !== family) return false;
    if (!tokens.length) return true;
    return tokens.every((tok) => item.searchText.includes(tok));
  });
}

export function parseGalleryParams(search, familiesById) {
  const params = new URLSearchParams(search || '');
  const rawFamily = (params.get('family') || '').trim();
  const rawQuery = (params.get('q') || '').trim();
  const rawOpen = (params.get('open') || '').trim();

  let family = 'all';
  let unknownFamily = null;
  if (rawFamily && rawFamily !== 'all') {
    if (familiesById && familiesById.has(rawFamily)) {
      family = rawFamily;
    } else {
      unknownFamily = rawFamily;
    }
  }

  return {
    family,
    query: rawQuery,
    open: rawOpen || null,
    unknownFamily,
  };
}

export function buildGallerySearch({ family = 'all', query = '', open = null } = {}) {
  const params = new URLSearchParams();
  if (family && family !== 'all') params.set('family', family);
  const trimmedQuery = String(query || '').trim();
  if (trimmedQuery) params.set('q', trimmedQuery);
  if (open) params.set('open', open);
  const encoded = params.toString();
  return encoded ? `?${encoded}` : '';
}

export function getQuickFamilies(enriched, activeFamily = 'all') {
  const picks = [];
  const seen = new Set();
  for (const id of QUICK_FAMILY_IDS) {
    const fam = enriched.familiesById.get(id);
    if (fam && !seen.has(fam.family)) {
      picks.push(fam);
      seen.add(fam.family);
    }
  }
  if (activeFamily && activeFamily !== 'all' && !seen.has(activeFamily)) {
    const active = enriched.familiesById.get(activeFamily);
    if (active) picks.unshift(active);
  }
  return picks;
}
