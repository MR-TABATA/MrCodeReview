import { h } from './dom';
import { displayRecipeTitle } from './historyview';
import { msg, type Lang } from './i18n';
import type { AspectRow, AspectStats } from './aspectstats';
import type { RecipeCheckItem, RecipeCheckReport } from './types';

const pct = (p: number | null): string => (p === null ? '−' : `${p}%`);

function card(label: string, value: string): HTMLElement {
  return h('div', { class: 'aspect-card' }, h('div', { class: 'aspect-card-t' }, label), h('div', { class: 'aspect-card-n' }, value));
}

/** 判断の内訳の横棒。幅は、その観点の仕分けの合計に対する割合。合計が 0 なら、空の棒。 */
function breakdownBar(r: AspectRow, lang: Lang): HTMLElement {
  const m = msg(lang).mainUi.aspects;
  const total = r.open + r.pending + r.done + r.wait + r.dismiss;
  const seg = (cls: string, n: number) => (n > 0 ? h('i', { class: `ab-${cls}`, style: `width:${(n / total) * 100}%` }) : null);
  return h(
    'div',
    { class: 'aspect-bar', title: m.breakdownTitle(r.open, r.pending, r.done, r.wait, r.dismiss), role: 'img', 'aria-label': m.breakdownTitle(r.open, r.pending, r.done, r.wait, r.dismiss) },
    ...(total === 0 ? [] : [seg('done', r.done), seg('wait', r.wait), seg('dismiss', r.dismiss), seg('pending', r.pending), seg('open', r.open)]),
  );
}

function aspectRow(r: AspectRow, lang: Lang, tools: ReadonlySet<string>, onHistory: (title: string) => void): HTMLElement {
  const m = msg(lang).mainUi.aspects;
  const name = displayRecipeTitle(r.title, lang);
  return h(
    'div',
    { class: 'aspect-row', 'data-aspect': r.title },
    h(
      'div',
      { class: 'aspect-name' },
      h('b', {}, name),
      tools.has(r.title) ? h('span', { class: 'badge' }, m.toolBadge) : null,
    ),
    h('div', { class: 'aspect-num' }, String(r.runs)),
    h('div', { class: 'aspect-num' }, String(r.findings)),
    breakdownBar(r, lang),
    h('div', { class: 'aspect-num', title: m.ignoreTitle }, pct(r.ignorePct)),
    h('button', { class: 'btn aspect-hist', type: 'button', title: m.historyBtnTitle(name), onclick: () => onHistory(name) }, m.historyBtn),
  );
}

/** リポジトリ側の観点の節に渡すもの。 */
export interface RepoRecipes {
  report: RecipeCheckReport | null;
  /** 検査できなかった理由（空なら、なし） */
  error: string;
  /** ファイルを開けなかった理由（空なら、なし） */
  openError: string;
  onOpen: (file: string, reveal: boolean) => void;
  onRecheck: () => void;
}

/** 問題の重さの順（エラーあり → 警告だけ → 問題なし）。同じ段の中では、元の順（id の順）のまま。 */
export function sortByProblem(items: readonly RecipeCheckItem[]): RecipeCheckItem[] {
  const rank = (it: RecipeCheckItem): number => (it.issues.some((i) => i.level === 'error') ? 0 : it.issues.length > 0 ? 1 : 2);
  return items.map((it, n) => ({ it, n })).sort((a, b) => rank(a.it) - rank(b.it) || a.n - b.n).map((x) => x.it);
}

function repoRecipeRow(item: RecipeCheckItem, lang: Lang, onOpen: (file: string, reveal: boolean) => void): HTMLElement {
  const m = msg(lang).mainUi.aspects;
  const errors = item.issues.filter((i) => i.level === 'error').length;
  const warnings = item.issues.length - errors;
  return h(
    'div',
    { class: 'rrecipe-row', 'data-recipe-file': item.file },
    h(
      'div',
      { class: 'rrecipe-head' },
      h('b', {}, item.id),
      item.file === `${item.id}.md` ? null : h('span', { class: 'hint rrecipe-file' }, item.file),
      item.issues.length === 0
        ? h('span', { class: 'hint rrecipe-ok' }, m.checkOk)
        : h(
            'span',
            { class: 'rrecipe-counts' },
            errors > 0 ? h('span', { class: 'badge rrecipe-err' }, m.errorCount(errors)) : null,
            warnings > 0 ? h('span', { class: 'badge rrecipe-warn' }, m.warningCount(warnings)) : null,
          ),
      h('span', { class: 'rrecipe-actions' },
        h('button', { class: 'btn rrecipe-btn', type: 'button', title: m.editTitle, onclick: () => onOpen(item.file, false) }, m.edit),
        h('button', { class: 'btn rrecipe-btn', type: 'button', title: m.revealTitle, onclick: () => onOpen(item.file, true) }, m.reveal),
      ),
    ),
    ...item.issues.map((i) => h('p', { class: `rrecipe-issue ${i.level === 'error' ? 'err' : 'hint'}` }, i.message)),
  );
}

/** このリポジトリの観点（`.mrcodereview/recipes/`）の節。観点が 1 つも無く、失敗もしていなければ、何も出さない。 */
function repoRecipesSection(r: RepoRecipes, lang: Lang): HTMLElement | null {
  const m = msg(lang).mainUi.aspects;
  const items = r.report?.recipes ?? [];
  if (items.length === 0 && !r.error) return null;
  return h(
    'section',
    { class: 'rrecipes' },
    h('div', { class: 'rrecipes-title' }, h('h3', {}, m.repoHeading), h('button', { class: 'btn rrecipe-btn', type: 'button', onclick: r.onRecheck }, m.recheck)),
    h('p', { class: 'hint' }, m.repoHint),
    r.error ? h('p', { class: 'err' }, m.checkFailed(r.error)) : null,
    r.openError ? h('p', { class: 'err' }, m.openFailed(r.openError)) : null,
    ...sortByProblem(items).map((it) => repoRecipeRow(it, lang, r.onOpen)),
  );
}

/**
 * 観点のページ。このリポジトリの観点（検査の結果つき）と、カード 4 枚と、観点ごとの表。履歴・ログへは、観点名で絞り込んで移る。
 * `tools`: tool 型の観点のタイトル（印を付ける）。
 */
export function aspectsPanel(stats: AspectStats, total: number, lang: Lang, tools: ReadonlySet<string>, onHistory: (title: string) => void, repo: RepoRecipes): HTMLElement {
  const m = msg(lang).mainUi.aspects;
  const repoSection = repoRecipesSection(repo, lang);
  if (stats.rows.length === 0) return h('div', { class: 'aspects' }, repoSection, h('p', { class: 'hint aspects-empty' }, m.empty));
  return h(
    'div',
    { class: 'aspects' },
    repoSection,
    h(
      'div',
      { class: 'aspect-cards' },
      card(m.cardAspects, String(stats.totals.aspects)),
      card(m.cardRuns, String(stats.totals.runs)),
      card(m.cardFindings, String(stats.totals.findings)),
      card(m.cardIgnore, pct(stats.totals.ignorePct)),
    ),
    h(
      'div',
      { class: 'aspect-table', role: 'table' },
      h(
        'div',
        { class: 'aspect-row aspect-head', role: 'row' },
        h('div', {}, m.colAspect),
        h('div', { class: 'aspect-num' }, m.colRuns),
        h('div', { class: 'aspect-num' }, m.colFindings),
        // 棒の見出しに、色の意味（凡例）を添える: 判断の内訳（未・判断待ち・済み・待ち・無視）
        h(
          'div',
          { class: 'aspect-bar-head' },
          h('span', {}, m.colBreakdown),
          h(
            'span',
            { class: 'aspect-legend' },
            ...(
              [
                ['open', m.legendOpen],
                ['pending', m.legendPending],
                ['done', m.legendDone],
                ['wait', m.legendWait],
                ['dismiss', m.legendDismiss],
              ] as const
            ).map(([k, label]) => h('span', { class: 'aspect-legend-item' }, h('i', { class: `ab-${k}` }), label)),
          ),
        ),
        h('div', { class: 'aspect-num', title: m.ignoreTitle }, m.colIgnore),
        h('div', {}),
      ),
      ...stats.rows.map((r) => aspectRow(r, lang, tools, onHistory)),
    ),
    h('p', { class: 'hint aspects-scope' }, m.scope(total)),
    stats.unreadable > 0 ? h('p', { class: 'err aspects-unreadable' }, m.unreadable(stats.unreadable)) : null,
  );
}
