// 「観点内容」のページ。各観点が何を見るかを、観点の本文から読み出して、README と同じ塊で並べる。

import { guideBlocks, guideGroupOf, guideModel, type GuideBlock, type GuideRow, type GuideSection } from './aspectguide';
import { h } from './dom';
import { displayRecipeTitle } from './historyview';
import { msg, type Lang } from './i18n';
import type { Recipe } from './types';
import { readmeEn, readmeJa } from 'virtual:mrcr-readme';

/** `code` と **太字** だけを、ノードにする（HTML としては解釈しない）。 */
function inline(text: string): Node[] {
  const out: Node[] = [];
  const re = /(`[^`]+`|\*\*[^*]+\*\*)/g;
  let last = 0;
  for (const m of text.matchAll(re)) {
    const i = m.index ?? 0;
    if (i > last) out.push(document.createTextNode(text.slice(last, i)));
    const tok = m[0];
    out.push(tok.startsWith('`') ? h('code', {}, tok.slice(1, -1)) : h('strong', {}, tok.slice(2, -2)));
    last = i + tok.length;
  }
  if (last < text.length) out.push(document.createTextNode(text.slice(last)));
  return out;
}

function blockNode(b: GuideBlock): HTMLElement {
  if (b.kind === 'h') return h('div', { class: 'guide-sub' }, ...inline(b.text));
  if (b.kind === 'li') return h('div', { class: `guide-li guide-li-${b.depth}` }, h('span', { class: 'guide-dot', 'aria-hidden': 'true' }, '・'), h('span', {}, ...inline(b.text)));
  return h('p', { class: 'guide-p' }, ...inline(b.text));
}

/** 行の「詳しく見る」。観点の本文の「何を見るか」（箇条書き）。 */
function details(r: Recipe | null, lang: Lang): HTMLElement | null {
  const m = msg(lang).mainUi.guide;
  const blocks = r ? guideBlocks(r.prompt) : null;
  if (!blocks) return null;
  return h('details', { class: 'guide-details' }, h('summary', {}, m.details), h('div', { class: 'guide-body' }, ...blocks.map(blockNode)));
}

function rowOf(row: GuideRow, lang: Lang): HTMLElement {
  const m = msg(lang).mainUi.guide;
  const r = row.recipe;
  return h(
    'tr',
    { class: 'guide-row', 'data-recipe': row.id, id: recipeAnchor(row.id) },
    h(
      'td',
      { class: 'guide-idcell' },
      h('code', { class: 'guide-id' }, row.id),
      row.suffix ? h('span', { class: 'muted guide-suffix' }, row.suffix) : null,
      r ? h('div', { class: 'guide-rtitle' }, displayRecipeTitle(r.title, lang)) : null,
      r && r.source === 'repo' ? h('span', { class: 'badge' }, guideGroupOf(r) === 'repo' ? m.repoBadge : m.overrideBadge) : null,
    ),
    h('td', { class: 'guide-text' }, h('div', {}, ...inline(row.text)), details(r, lang)),
  );
}

const groupAnchor = (key: string): string => `guide-group-${key}`;
const recipeAnchor = (id: string): string => `guide-r-${id}`;

/** 見出し・カードへ移る。移った先を、一瞬、光らせる（どこに着いたか分かるように）。URL（#）は変えない。 */
function jumpTo(anchor: string, e: Event): void {
  e.preventDefault();
  const el = document.getElementById(anchor);
  if (!el) return;
  el.scrollIntoView({ block: 'start', behavior: 'smooth' });
  el.classList.remove('guide-hit');
  void el.offsetWidth; // アニメーションを、最初からやり直す
  el.classList.add('guide-hit');
}

/** 観点内容のページの本体（見出しは、呼び出し側が `pageHeader` で付ける）。表は README のまま。`recipes` は、いまの言語で読んだ観点の一覧。 */
export function aspectGuidePanel(recipes: readonly Recipe[], lang: Lang): HTMLElement {
  const m = msg(lang).mainUi.guide;
  const sections = guideModel(recipes, lang === 'en' ? readmeEn : readmeJa);
  const headOf = (s: GuideSection): string => s.heading ?? m.groups[s.key];
  /** 目次の見出し: 記号（` と *）と、末尾の「（9 観点）」を除く */
  const indexHeadOf = (s: GuideSection): string => headOf(s).replace(/[`*]/g, '').replace(/\s*[（(][^）)]*[）)]\s*$/, '');
  const link = (anchor: string, text: string, cls: string): HTMLElement => h('a', { class: cls, href: `#${anchor}`, onclick: (e: Event) => jumpTo(anchor, e) }, text);
  const title = (row: GuideRow): string => (row.recipe ? displayRecipeTitle(row.recipe.title, lang) : row.id);
  const index = h(
    'nav',
    { class: 'guide-index', 'aria-label': m.indexLabel },
    ...sections.map((s) =>
      h(
        'div',
        { class: 'guide-index-row' },
        link(groupAnchor(s.key), indexHeadOf(s), 'guide-index-group'),
        h('span', { class: 'guide-index-items' }, ...s.rows.map((row) => link(recipeAnchor(row.id), title(row), 'guide-index-item'))),
      ),
    ),
  );
  return h(
    'div',
    { class: 'guide', id: 'guide-top' },
    h('p', { class: 'hint guide-intro' }, m.intro),
    sections.length === 0 ? h('p', { class: 'hint' }, m.empty) : index,
    ...sections.map((s) =>
      h(
        'section',
        { class: `guide-group guide-group-${s.key}`, id: groupAnchor(s.key) },
        h('h3', { class: 'guide-group-head' }, ...inline(headOf(s)), h('span', { class: 'spacer' }), link('guide-top', `↑ ${m.toTop}`, 'guide-top-link')),
        s.intro ? h('p', { class: 'guide-group-intro' }, ...inline(s.intro)) : null,
        h(
          'table',
          { class: 'guide-table' },
          h('thead', {}, h('tr', {}, h('th', {}, m.colId), h('th', {}, m.colFocus))),
          h('tbody', {}, ...s.rows.map((row) => rowOf(row, lang))),
        ),
      ),
    ),
  );
}
