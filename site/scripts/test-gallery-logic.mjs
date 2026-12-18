#!/usr/bin/env node
// Zero-dependency logic and manifest integrity regression tests for the Gallery.
// Run: node --test site/scripts/test-gallery-logic.mjs

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, existsSync } from 'node:fs';
import { resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  FEATURED_IDS,
  FAMILY_META,
  enrichManifest,
  displayTitleForContext,
  filterExamples,
  parseGalleryParams,
  buildGallerySearch,
  getQuickFamilies,
  formatFamilyLabel,
  normalizeExampleTitle,
} from '../static/js/gallery-data.js';

const __dirname = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(__dirname, '../..');
const manifestPath = resolve(repoRoot, 'site/static/examples-index.json');
const homeScriptPath = resolve(repoRoot, 'site/static/js/home.js');

assert.ok(
  existsSync(manifestPath),
  `Missing ${manifestPath}. Run "node scripts/build-site.mjs" first.`,
);

const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'));
const enriched = enrichManifest(manifest);

test('all FEATURED_IDS exist in examples-index.json including chart/01_bar', () => {
  assert.ok(FEATURED_IDS.length >= 9, `Expected >=9 featured IDs, got ${FEATURED_IDS.length}`);
  assert.ok(FEATURED_IDS.includes('chart/01_bar'), 'Featured list must use chart/01_bar');
  assert.ok(!FEATURED_IDS.includes('chart/01_basic'), 'Broken chart/01_basic ID must not remain');

  const missing = FEATURED_IDS.filter((id) => !enriched.examplesById.has(id));
  assert.deepEqual(missing, [], `Missing featured examples in manifest: ${missing.join(', ')}`);

  const homeSrc = readFileSync(homeScriptPath, 'utf8');
  assert.ok(!homeSrc.includes('chart/01_basic'), 'home.js must not reference chart/01_basic');
  assert.ok(homeSrc.includes('FEATURED_IDS'), 'home.js must import FEATURED_IDS from gallery-data.js');

  const featuredTitles = FEATURED_IDS.map((id) =>
    displayTitleForContext(enriched.examplesById.get(id), { forceQualify: true }),
  );
  assert.equal(new Set(featuredTitles).size, featuredTitles.length, 'Featured card titles must all be unique');
  assert.ok(!featuredTitles.includes('Basic'), 'Featured cards must not have bare "Basic" titles');
});

test('all families have formatted human-readable labels and belong to a group', () => {
  assert.ok(enriched.families.length >= 40, `Expected full family corpus, got ${enriched.families.length}`);

  const rawSlugPattern = /^[a-z0-9]+(?:[-_][a-z0-9]+)*$/;
  for (const fam of enriched.families) {
    assert.ok(
      !rawSlugPattern.test(fam.label),
      `Family "${fam.family}" still renders as raw lowercase/slug label "${fam.label}"`,
    );
    assert.ok(fam.group && fam.group.length > 0, `Family "${fam.family}" is missing a group`);
  }

  assert.equal(formatFamilyLabel('cloud-aws'), 'AWS');
  assert.equal(formatFamilyLabel('cloud-k8s'), 'Kubernetes');
  assert.equal(formatFamilyLabel('chen'), 'Chen ER');
  assert.equal(formatFamilyLabel('activity_new'), 'Activity (New)');
  assert.equal(formatFamilyLabel('custom_new_family'), 'Custom New Family');

  const groupedCount = enriched.familyGroups.reduce((acc, g) => acc + g.families.length, 0);
  assert.equal(groupedCount, enriched.families.length, 'Every family must appear in exactly one group');
});

test('all examples have strictly unique display titles in All view and no bare Basic duplicates', () => {
  const seenAll = new Map();
  const duplicatePairs = [];

  for (const ex of enriched.examples) {
    const title = displayTitleForContext(ex, { familyFilter: 'all' });
    assert.notEqual(title, 'Basic', `Example ${ex.id} must not render bare "Basic" title`);
    if (seenAll.has(title)) {
      duplicatePairs.push(`${title}: ${seenAll.get(title)} vs ${ex.id}`);
    } else {
      seenAll.set(title, ex.id);
    }
  }

  assert.deepEqual(duplicatePairs, [], `Duplicate titles found in All view: ${duplicatePairs.join('; ')}`);

  // Same-family collision (class/06_abstract_interface vs class/13_abstract_interface)
  const cls06 = enriched.examplesById.get('class/06_abstract_interface');
  const cls13 = enriched.examplesById.get('class/13_abstract_interface');
  if (cls06 && cls13) {
    const t06 = displayTitleForContext(cls06, { familyFilter: 'class' });
    const t13 = displayTitleForContext(cls13, { familyFilter: 'class' });
    assert.notEqual(t06, t13, 'Same-family duplicate titles must be disambiguated');
  }
});

test('acronym and title normalization fixes raw prettyTitle artifacts', () => {
  assert.equal(normalizeExampleTitle('Weak Eer'), 'Weak EER');
  assert.equal(normalizeExampleTitle('Style Uml2'), 'Style UML2');
  assert.equal(normalizeExampleTitle('Simple Saas'), 'Simple SaaS');
  assert.equal(normalizeExampleTitle('Ecommerce Stack'), 'E-Commerce Stack');
  assert.equal(normalizeExampleTitle('Chapter10 Parity'), 'Chapter 10 Parity');
  assert.equal(normalizeExampleTitle('Listsprites Openiconic'), 'Listsprites (OpenIconic)');
});

test('URL state parsing and canonical query serialization preserve family, q, and open', () => {
  const parsed = parseGalleryParams('?family=sequence&q=loop&open=gantt%2F01_basic', enriched.familiesById);
  assert.deepEqual(parsed, {
    family: 'sequence',
    query: 'loop',
    open: 'gantt/01_basic',
    unknownFamily: null,
  });

  const unknown = parseGalleryParams('?family=does-not-exist&q=foo', enriched.familiesById);
  assert.deepEqual(unknown, {
    family: 'all',
    query: 'foo',
    open: null,
    unknownFamily: 'does-not-exist',
  });

  assert.equal(buildGallerySearch({ family: 'all', query: '', open: null }), '');
  assert.equal(
    buildGallerySearch({ family: 'sequence', query: 'loop', open: null }),
    '?family=sequence&q=loop',
  );
  assert.equal(
    buildGallerySearch({ family: 'all', query: '  ', open: 'gantt/01_basic' }),
    '?open=gantt%2F01_basic',
  );
});

test('search filtering supports multi-token queries and family aliases', () => {
  const seqLoop = filterExamples(enriched, { family: 'sequence', query: 'loop' });
  assert.ok(seqLoop.length >= 1, 'Expected sequence + loop to match');
  assert.ok(seqLoop.some((x) => x.id === 'sequence/05_alt_opt_loop'));

  const deadEnd = filterExamples(enriched, { family: 'gantt', query: 'sequence' });
  assert.equal(deadEnd.length, 0, 'Expected gantt + sequence to be an empty compound filter');

  const allSeq = filterExamples(enriched, { family: 'all', query: 'sequence' });
  assert.ok(allSeq.length >= 20, 'Expected broad matches when searching all families for sequence');

  const k8sMatches = filterExamples(enriched, { family: 'all', query: 'k8s' });
  assert.ok(k8sMatches.some((x) => x.family === 'cloud-k8s'), 'Alias "k8s" should match cloud-k8s');

  const erMatches = filterExamples(enriched, { family: 'all', query: 'er' });
  assert.ok(erMatches.some((x) => x.family === 'chen'), 'Alias "er" should match chen');

  // Quick families rail always includes active non-quick family
  const quickWithChen = getQuickFamilies(enriched, 'chen');
  assert.equal(quickWithChen[0].family, 'chen', 'Active non-quick family should be pinned in quick rail');

  // Every known family in manifest has metadata
  const missingMeta = enriched.families.filter((f) => !FAMILY_META[f.family]).map((f) => f.family);
  assert.deepEqual(missingMeta, [], `Families missing FAMILY_META entries: ${missingMeta.join(', ')}`);
});
