import { h } from './dom';
import { displayRecipeTitle } from './historyview';
import { DEFAULT_LANG, msg, type Lang } from './i18n';
import { ut } from './uitext';
import { DOC_IDS, isSelectOnly, TARGETED_SECURITY_IDS, TERRAFORM_IDS, TERRAFORM_LABEL } from './recipescope';
import type { SkipWhy } from './runplan';
import type { Recipe } from './types';

/** 今回の実行から外した観点（理由ごとにまとめたもの）。 */
export interface SkippedGroup {
  reason: string;
  why: SkipWhy;
  titles: string[];
  /** カードに「今回は実行しない」の印を付ける観点の id */
  ids: string[];
}

export interface RecipeBarState {
  recipes: Recipe[];
  checkedIds: Set<string>;
  running: string; // 実行中のレシピタイトルまたはID（空なら待機中）
  runIndex?: number; // 複数実行中のインデックス（0始まり）
  totalRuns?: number;
  disabledReason?: string;
  /** 今回走らせる件数。チェックした件数より少ないときは、外した観点がある（無ければ、チェックした件数） */
  runCount?: number;
  /** 今回の実行から外した観点 */
  skipped?: SkippedGroup[];
  /** 「前回のレビューの続き」を選んでいて、前回の実行に含まれない観点があるときの注記（事実だけ。無ければ空） */
  baseNote?: string;
  collapsed?: boolean;
  /** まとめて実行中に、すでに終わった観点の id */
  doneIds?: Set<string>;
  /** この差分に向かないので、いま隠している観点の数 */
  hiddenCount?: number;
  /** 隠している観点も、すべて出しているか */
  showAll?: boolean;
  estimatedTokens?: number | null;
  estimatedTimeText?: string;
  runError?: string;
  specSlot?: HTMLElement | null;
  /** 観点の指示文（「観点の中身を見る」）。観点の区画の中、チップの下に出す。無ければ出さない */
  infoSlot?: HTMLElement | null;
  /** 「送る内容」（ファイル・トークン・範囲）。下の操作バーの左に出す。無ければ出さない */
  sendSlot?: HTMLElement | null;
  /** 「前回の続きから」のボタンの文言。観点を 1 つだけ選んでいて、その観点に前回があるときだけ（無ければ出さない） */
  continueLabel?: string;
  continueTitle?: string;
}

export interface RecipeBarActions {
  onToggle(recipeId: string, checked: boolean): void;
  onSelectAll(): void;
  onClearAll(): void;
  onRun(): void;
  onContinue?(): void;
  onCancel(): void;
  onExpand(): void;
  onToggleShowAll(): void;
}

export function recipeBar(st: RecipeBarState, acts: RecipeBarActions, lang: Lang = DEFAULT_LANG): HTMLElement {
  const m = msg(lang).recipeBar;
  const isBusy = !!st.running;
  const checkedCount = st.checkedIds.size;
  const progress = st.totalRuns && st.totalRuns > 1 ? ` (${(st.runIndex ?? 0) + 1}/${st.totalRuns})` : '';

  // 実行ボタンのラベル
  let runLabel: string;
  if (isBusy) {
    runLabel = m.runningLabel(progress);
  } else if (checkedCount === 0) {
    runLabel = m.selectAngles;
  } else if (checkedCount === 1) {
    const firstId = [...st.checkedIds][0];
    const r = st.recipes.find((x) => x.id === firstId);
    const dispTitle = r ? displayRecipeTitle(r.title, lang) : '';
    runLabel = r ? m.runSingle(dispTitle) : m.runFallback;
  } else {
    runLabel = m.runMultiple(checkedCount);
  }
  // 実行できない観点を外すときは、走る件数と、外すものを、ボタンに出す（チェックの数と食い違うので、黙らない）
  // 全体を止めているときは、止める理由だけを出す（外した観点の注記は、同じ理由の重複になる）
  const skippedGroups = st.disabledReason ? [] : (st.skipped ?? []);
  const runCount = st.runCount ?? checkedCount;
  if (!isBusy && skippedGroups.length > 0 && runCount > 0) {
    const kinds = new Set(skippedGroups.map((g) => g.why));
    const what = kinds.size > 1 ? m.skipWhatMixed : kinds.has('spec') ? m.skipWhatSpec : m.skipWhatLlm;
    runLabel = m.runSkipping(runCount, what);
  }

  const canRun = !isBusy && checkedCount > 0 && !st.disabledReason;

  // チェックボックス一覧
  const chipOf = (r: Recipe): HTMLElement => {
    const isChecked = st.checkedIds.has(r.id);
    const isTool = r.kind === 'tool';
    const isCurrentRunning = isBusy && (st.running === r.title || st.running === r.id);
    const isDone = isBusy && !!st.doneIds?.has(r.id);
    const isWaiting = isBusy && isChecked && !isCurrentRunning && !isDone;
    // 実行できなくて、今回は外す観点（チェックは残る）。理由は、カードのツールチップと、ボタンの下の注記に出す
    const skipReason = isChecked && !isBusy ? skippedGroups.find((g) => g.ids.includes(r.id))?.reason : undefined;

    const cb = h('input', {
      type: 'checkbox',
      disabled: isBusy,
      ...(isChecked ? { checked: true } : {}),
      onchange: (e) => {
        acts.onToggle(r.id, (e.target as HTMLInputElement).checked);
      },
      onclick: (e) => {
        acts.onToggle(r.id, (e.target as HTMLInputElement).checked);
      },
    });

    const label = h(
      'label',
      {
        class: `recipe-chip ${isChecked ? 'checked' : ''} ${isCurrentRunning ? 'running' : ''} ${isDone ? 'done' : ''} ${isWaiting ? 'waiting' : ''} ${skipReason ? 'skipped' : ''}`,
        ...(skipReason ? { title: skipReason } : {}),
      },
      cb,
      h('span', { class: 'recipe-title' }, displayRecipeTitle(r.title, lang)),
      isCurrentRunning ? h('span', { class: 'chip-spin', role: 'status', 'aria-label': m.runningLabel('') }) : null,
      isDone ? h('span', { class: 'chip-done', 'aria-hidden': 'true' }, '✓') : null,
      isTool ? h('span', { class: 'badge tool' }, 'Tool') : null,
      skipReason ? h('span', { class: 'badge skip' }, m.skipBadge) : null,
    );

    return label;
  };
  const isTf = (r: Recipe): boolean => TERRAFORM_IDS.includes(r.id);
  const isDoc = (r: Recipe): boolean => DOC_IDS.includes(r.id);
  const isTargeted = (r: Recipe): boolean => TARGETED_SECURITY_IDS.includes(r.id);
  const plainChips = st.recipes.filter((r) => !isTf(r) && !isDoc(r) && !isTargeted(r)).map(chipOf);
  // 見出しつきの塊（対象を絞ったセキュリティ・Terraform・文書）。出す塊だけ、この順に並べる。
  // 対象を絞ったセキュリティは、広く当てはまる順（TARGETED_SECURITY_IDS の並び）
  const groups = [
    { label: m.groupTargetedSecurity, chips: TARGETED_SECURITY_IDS.map((id) => st.recipes.find((r) => r.id === id)).filter((r): r is Recipe => !!r).map(chipOf) },
    { label: TERRAFORM_LABEL, chips: st.recipes.filter(isTf).map(chipOf) },
    { label: m.groupDocs, chips: st.recipes.filter(isDoc).map(chipOf) },
  ].filter((g) => g.chips.length);

  const selectAllBtn = h(
    'button',
    {
      class: 'link-btn',
      // 選んだときだけ走る観点（conventions・対象を絞ったセキュリティ）は「すべて選ぶ」に含まれないので、それを除いた数と比べる
      disabled: isBusy || st.recipes.filter((r) => !isSelectOnly(r)).every((r) => st.checkedIds.has(r.id)),
      onclick: acts.onSelectAll,
    },
    m.selectAll,
  );

  const clearAllBtn = h(
    'button',
    {
      class: 'link-btn',
      disabled: isBusy || checkedCount === 0,
      onclick: acts.onClearAll,
    },
    m.clearAll,
  );

  const showAllBtn =
    st.showAll || st.hiddenCount
      ? h(
          'button',
          { class: 'link-btn', type: 'button', disabled: isBusy, onclick: acts.onToggleShowAll },
          st.showAll ? m.showFitOnly : m.showAllRecipes(st.hiddenCount ?? 0),
        )
      : null;

  // ボタンのすぐ下に出す注記: 全体を止める理由／外した観点と理由／前回の続きの事実
  const notes: string[] = [];
  if (st.disabledReason) notes.push(st.disabledReason);
  for (const g of skippedGroups) notes.push(m.skipNotice(g.titles, g.reason));
  if (st.baseNote) notes.push(st.baseNote);

  const runBtn = h(
    'button',
    {
      class: 'run main-run-btn',
      disabled: !canRun,
      title: notes.join('\n'),
      onclick: acts.onRun,
    },
    runLabel,
  );

  const hints: string[] = [];
  if (st.estimatedTokens) {
    hints.push(m.estTokens(st.estimatedTokens.toLocaleString()));
  }
  if (st.estimatedTimeText) {
    hints.push(m.estTime(st.estimatedTimeText));
  }

  const cancelBtn = isBusy
    ? h('button', { class: 'cancel-btn', onclick: acts.onCancel }, m.cancel)
    : null;

  // 前回があるときだけ。押すと、前回のレビューの続きを範囲にして、そのまま実行する
  const continueBtn =
    st.continueLabel && acts.onContinue
      ? h('button', { class: 'continue-run-btn', disabled: !canRun, title: st.continueTitle ?? '', onclick: acts.onContinue }, st.continueLabel)
      : null;
  const runGroup = h('div', { class: 'run-button-group' }, runBtn, cancelBtn);

  if (st.collapsed) {
    return h(
      'section',
      { class: 'recipe-bar-top recipe-bar-folded' },
      h('button', { class: 'recipe-bar-expand', type: 'button', onclick: acts.onExpand }, m.expandNewReview),
    );
  }

  const sect = (title: string, ...children: (Node | null)[]): HTMLElement => h('section', { class: 'run-sect' }, h('h3', { class: 'run-sect-title' }, title), ...children);

  // 区画: 観点（その中に、チップ → 参照する設計書・仕様書 → Terraform・文書のグループ → 観点の中身）→ 下の操作バー（送る内容・見積もり・前回の続き・実行）。
  // 参照する設計書・仕様書は、それを使う観点（「設計書・仕様書との一致」）のチップのすぐ下、Terraform の上に出す
  return h(
    'div',
    { class: 'run-form' },
    sect(
      m.sectionAspects,
      // 観点のチップ一覧（一般観点およびTerraform・文書グループ）
      ...(plainChips.length || !groups.length ? [h('div', { class: 'recipe-chips' }, ...plainChips)] : []),
      st.specSlot ?? null,
      ...groups.map((g) =>
        h(
          'div',
          { class: 'recipe-group' },
          h('div', { class: 'recipe-group-label' }, g.label),
          h('div', { class: 'recipe-chips' }, ...g.chips),
        ),
      ),
      h('div', { class: 'recipe-bar-meta' }, h('span', { class: 'recipe-chips-tools' }, selectAllBtn, clearAllBtn, showAllBtn)),
      st.infoSlot ?? null,
    ),
    // ページの下に付く操作バー。長いページでも、実行ボタンが、いつも見える
    h(
      'div',
      { class: 'actbar', role: 'group' },
      h(
        'div',
        { class: 'actbar-info' },
        st.sendSlot ?? null,
        hints.length ? h('span', { class: 'muted hint' }, hints.join(ut(lang).misc.hintSep)) : null,
        st.runError ? h('span', { class: 'err' }, st.runError) : null,
        ...(st.disabledReason ? [h('span', { class: 'disabled-reason' }, st.disabledReason)] : []),
        ...skippedGroups.map((g) => h('span', { class: 'disabled-reason skip-note' }, m.skipNotice(g.titles, g.reason))),
        ...(st.baseNote ? [h('span', { class: 'muted hint' }, st.baseNote)] : []),
      ),
      h('div', { class: 'actbar-buttons' }, continueBtn, runGroup),
    ),
  );
}
