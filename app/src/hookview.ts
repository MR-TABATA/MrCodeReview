// 設定画面の「Git フック」タブ。コミットのあとに、自動でレビューを走らせる（post-commit）。ON/OFF と観点、設計書を、見て、変える。
//
// - 状態の読み取りと、ON/OFF の反映は、Rust（`hook_status` / `hook_set`）。ここは、見せるだけ。
// - フックの置き場（.git/hooks）に書けない・mrcr（CLI）が無い、は、押せない理由として、そのまま見せる。
// - 観点と設計書は、保存するまで、画面で選んだ値（draft）と、保存済みの値（status）を分けて持つ。
// - 設計書の入力欄は、打つたびに画面を作り直さない（フォーカスが外れる）。打った値は状態に入れておき、ボタンを押したときに渡す。
//   設計書が要る観点なのに設計書が空、などの確認は、Rust 側（`hooks::validate_for_enable`）が、理由つきで断る。

import { h } from './dom';
import { formatWhen, shortCommit } from './historyview';
import { getAppLang, msg, type Lang } from './i18n';
import { CODE_IDS, CONVENTIONS_ID, DOC_IDS, isSelectOnly, TARGETED_SECURITY_IDS, TERRAFORM_IDS } from './recipescope';
import type { HookRun, HookStatus, Recipe, RepoTrust } from './types';

export const INSTALL_CMD = 'brew install mr-tabata/tap/mrcr';
export const INSTALL_CMD_NPM = 'npm i -g @mr-tabata/mrcr';

export interface HookUiState {
  status: HookStatus | null;
  /** 画面で選んでいる観点。保存するまで、`status.recipes` とは別。null なら、`status.recipes` のまま */
  draft: string[] | null;
  /** 画面で入れている設計書のパス（1 行に 1 つ）。null なら、`status.specs` のまま（空文字は「指定なし」） */
  specDraft: string | null;
  /** 画面で入れている、設計書フォルダ（リポジトリの外）の設計書のパス（1 行に 1 つ）。null なら、`status.ext_specs` のまま */
  extSpecDraft: string | null;
  busy: boolean;
  /** 操作（ON/OFF・保存）の失敗。次の操作を始めるまで、残す（自動更新では、消さない） */
  error: string;
  /** 状態の読み取りの失敗。次の読み取りが成功したら、消える */
  loadError: string;
  /** このリポジトリの観点・指示の、確認の状態（読めていなければ null） */
  trust: RepoTrust | null;
  trustBusy: boolean;
  /** 確認の操作の失敗。次の操作を始めるまで、残す */
  trustError: string;
  /** 確認の状態の読み取りの失敗。読めたら、消える。あるあいだは、確認が済んでいるか分からないので、使わない側に倒す */
  trustLoadError: string;
}

export const newHookUi = (): HookUiState => ({ status: null, draft: null, specDraft: null, extSpecDraft: null, busy: false, error: '', loadError: '', trust: null, trustBusy: false, trustError: '', trustLoadError: '' });

export interface HookActions {
  /** ON/OFF にする。観点と設計書は、いま画面にあるもの（設計書は、無ければ空の配列） */
  toggle(enabled: boolean, recipes: string[], specs: string[], extSpecs: string[]): void;
  /** ON のまま、観点と設計書を保存する */
  save(recipes: string[], specs: string[], extSpecs: string[]): void;
  /** 観点の選択が変わった（まだ保存しない） */
  pick(recipes: string[]): void;
  /** このリポジトリの観点・指示を、使ってよいと確認する。`hash` は、画面に見せた内容のハッシュ（違う内容を確認したことにしないため） */
  trustConfirm(hash: string): void;
  /** 確認を取り消す */
  trustRevoke(): void;
  /** 規約ファイル（CLAUDE.md・AGENTS.md）の確認。観点・指示の確認とは別 */
  trustConfirmConv(hash: string): void;
  trustRevokeConv(): void;
  /** 状態と実行ログを、いま読み直す（開いている間は、自動でも読み直される） */
  refresh(): void;
}

/** フックで選べる観点。LLM の観点（LLM を使わない観点は、フックでは走らせない）。設計書が要るものも含む（設計書を指定すれば使える）。 */
export const selectableRecipes = (recipes: Recipe[]): Recipe[] => recipes.filter((r) => r.kind === 'llm');

/** いま画面で選んでいる観点。 */
export const currentRecipes = (st: HookUiState): string[] => st.draft ?? st.status?.recipes ?? [];

/** 入力欄の文字（1 行に 1 つ）を、設計書のパスの並びにする。前後の空白と空行は捨てる。 */
export const parseSpecLines = (text: string): string[] =>
  text
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter((l) => l !== '');

/** 状態にある設計書を、入力欄の文字にする（古い状態の `spec` だけでも読む）。 */
export const specsToText = (s: { spec: string | null; specs?: string[] }): string => (s.specs && s.specs.length > 0 ? s.specs.join('\n') : (s.spec ?? ''));

/** いま画面にある設計書のパス（無ければ空の配列）。 */
export const currentSpecs = (st: HookUiState): string[] => parseSpecLines(st.specDraft ?? (st.status ? specsToText(st.status) : ''));

export type RecipeGroupKey = 'code' | 'targeted' | 'tf' | 'doc' | 'other';

/** 観点が、どの種類か。分け方は、観点のボタン（recipescope）と同じ。設計書と照合する `spec` は、コードの観点。自分で足した観点は、その他。 */
export function groupOf(r: Recipe): RecipeGroupKey {
  if (TERRAFORM_IDS.includes(r.id)) return 'tf';
  if (TARGETED_SECURITY_IDS.includes(r.id)) return 'targeted';
  if (DOC_IDS.includes(r.id)) return 'doc';
  if (CODE_IDS.includes(r.id) || r.id === 'spec') return 'code';
  return r.source === 'builtin' ? 'code' : 'other';
}

/** 種類ごとにまとめる（コード → 対象を絞ったセキュリティ → Terraform → 文書 → その他の順。空の種類は出さない。種類の中は、渡された順）。 */
export function groupedRecipes(recipes: Recipe[]): { key: RecipeGroupKey; items: Recipe[] }[] {
  const order: RecipeGroupKey[] = ['code', 'targeted', 'tf', 'doc', 'other'];
  return order.map((key) => ({ key, items: recipes.filter((r) => groupOf(r) === key) })).filter((g) => g.items.length > 0);
}

/** 実行ログの 1 回ぶん（コミット・状態・観点ごとの結果・終了のメッセージ）。 */
/**
 * フックの実行 1 回ぶんの 1 行。ログで、レビューの行（履歴と同じ書式）と、同じ列に並ぶ。
 * 左から: 先頭の欄（空。履歴の行と、同じ幅）・日時・「フック」と件名（と状態）・コミット・指摘の件数・所要時間。押すと、観点ごとの内訳と終わりのメッセージが、行の下に開く。
 */
export function hookRunRow(r: HookRun, lang: Lang = getAppLang(), o: { expanded: boolean; onToggle: () => void } = { expanded: false, onToggle: () => {} }): HTMLElement {
  const m = msg(lang).hookUi;
  // 件名の欄（コミットは、別の列）。コミットの記録が無い従来の 1 行は、その旨を出す
  const subject = r.commit ? (r.subject ?? '') : m.runNoCommit;
  const rows = r.steps.map((st) =>
    h(
      'div',
      { class: `hookstep${st.ok ? '' : ' hookstep-failed'}` },
      h('span', { class: 'hookstep-pos' }, `[${st.index}/${st.total}]`),
      h('code', { class: 'hookstep-recipe' }, st.recipe),
      h('span', { class: 'hookstep-result' }, st.ok ? m.stepOk(st.findings) : `${m.stepFailed}${st.error ? `: ${st.error}` : ''}`),
      h('span', { class: 'muted hookstep-time' }, m.secs(st.ms)),
    ),
  );
  // 実行中は、次の観点が「実行中…」であることを見せる
  if (r.state === 'running' && r.recipes.length > r.steps.length) {
    const i = r.steps.length;
    rows.push(
      h(
        'div',
        { class: 'hookstep hookstep-running' },
        h('span', { class: 'hookstep-pos' }, `[${i + 1}/${r.recipes.length}]`),
        h('code', { class: 'hookstep-recipe' }, r.recipes[i]),
        h('span', { class: 'hookstep-result' }, m.stepRunning),
      ),
    );
  }
  const detail = o.expanded
    ? h(
        'div',
        { class: 'hookrun-detail', onclick: (e: Event) => e.stopPropagation() },
        ...rows,
        ...(r.notes ?? []).map((n) => h('div', { class: 'muted hookrun-note' }, `${m.runNoteLabel}: ${n}`)),
        r.message ? h('div', { class: r.state === 'failed' ? 'err hookrun-msg' : 'muted hookrun-msg' }, `→ ${r.message}`) : null,
      )
    : null;
  return h(
    'li',
    { class: `hookrun hookrun-${r.state}${o.expanded ? ' expanded' : ''}`, onclick: o.onToggle },
    h('span', { class: 'hlead' }),
    h('span', { class: 'hwhen' }, formatWhen(r.started_at_ms, lang)),
    h(
      'span',
      { class: 'h1' },
      h('span', { class: 'badge' }, m.runKind),
      h('span', { class: 'ht hookrun-commit', title: subject }, subject),
    ),
    h('span', { class: 'hcommit', title: r.commit ?? '' }, shortCommit(r.commit)),
    h('span', { class: 'hfind' }, r.findings === null ? '' : msg(lang).historyView.findingsCount(r.findings)),
    // 右端の欄: 状態の印（幅をそろえる）と、所要時間。レビューの行の、仕分けの件数と、同じ幅
    h(
      'span',
      { class: 'hcounts-empty hdur' },
      h('span', { class: `hookrun-state hookrun-state-${r.state}` }, m.runState(r.state)),
      h('span', { class: 'hdur-t' }, r.ms === null ? '' : m.secs(r.ms)),
    ),
    detail,
  );
}

/** 「ON にする」を押せない理由（押せるなら null）。表示用の文は、呼び出し側が出す。 */
export function enableBlock(st: HookUiState): 'busy' | 'cli' | 'blocked' | 'no-recipes' | null {
  const s = st.status;
  if (!s) return 'busy';
  if (st.busy) return 'busy';
  if (s.blocked) return 'blocked';
  if (!s.cli) return 'cli';
  if (currentRecipes(st).length === 0) return 'no-recipes';
  return null;
}

/** 「フックが呼び出す mrcr」の行。入っているときは、フックに**実際に書かれている**パス（いま見つかるものと違えば、その注記も）。入っていなければ、ON にしたときに使うもの。 */
function cliLines(s: HookStatus, m: ReturnType<typeof msg>['hookUi']): HTMLElement[] {
  if (s.installed && s.hook_cli) {
    const lines = [h('p', { class: 'muted' }, m.cliPath(s.hook_cli))];
    if (s.cli && s.cli !== s.hook_cli) lines.push(h('p', { class: 'muted' }, m.cliDiffers(s.cli)));
    return lines;
  }
  return [s.cli ? h('p', { class: 'muted' }, m.cliWillUse(s.cli)) : h('p', { class: 'err' }, m.cliMissing(INSTALL_CMD, INSTALL_CMD_NPM))];
}

/** 確認の状態の文。 */
export function trustStateText(t: RepoTrust, m: ReturnType<typeof msg>['hookUi']): string {
  switch (t.state) {
    case 'no-files':
      return m.trustNone;
    case 'trusted':
      return m.trustStateTrusted;
    case 'never-confirmed':
      return m.trustStateNever;
    case 'changed':
      return m.trustStateChanged;
    default:
      return m.trustStateUnreadable;
  }
}

/** 確認が済んでいないため、リポジトリのファイルが使われない状態か。確認するものが無い・確認済みなら false。読み取りに失敗したときは、確認が済んでいるか分からないので、true（使わない側に倒す）。まだ読んでいない（失敗もしていない）ときは false。 */
export const trustLocked = (st: HookUiState): boolean => (!!st.trust && st.trust.state !== 'no-files' && st.trust.state !== 'trusted') || (!st.trust && st.trustLoadError !== '');

/** 観点 conventions を、選べない理由（選べるなら null）。規約ファイルが無い・未確認・確認のあとに変わった・状態を読めない。 */
export function conventionsBlock(st: HookUiState): 'none' | 'unconfirmed' | null {
  const c = st.trust?.conventions;
  if (!c) return st.trustLoadError !== '' ? 'unconfirmed' : null;
  if (c.state === 'trusted') return null;
  return c.state === 'no-files' ? 'none' : 'unconfirmed';
}

/** 規約ファイル（観点 conventions が送る）の確認の枠。送るファイルの名前と文字数を見せる。読める規約ファイルも、読まなかった理由も無ければ、何も出さない。 */
export function conventionsSection(st: HookUiState, act: Pick<HookActions, 'trustConfirmConv' | 'trustRevokeConv'>, lang: Lang = getAppLang()): HTMLElement | null {
  const m = msg(lang).hookUi;
  const c = st.trust?.conventions;
  if (!c || (c.state === 'no-files' && c.notes.length === 0)) return null;
  const canConfirm = c.state === 'never-confirmed' || c.state === 'changed';
  const text = { 'no-files': m.convNone, trusted: m.convStateTrusted, 'never-confirmed': m.convStateNever, changed: m.convStateChanged, unreadable: m.convStateUnreadable }[c.state];
  return h(
    'div',
    { class: `hooktrust hooktrust-conventions hooktrust-${c.state}` },
    h('h4', {}, m.convTitle),
    h('p', { class: 'muted' }, m.convDesc),
    h('p', { class: c.state === 'trusted' ? 'muted' : 'err' }, text),
    c.files.length ? h('div', { class: 'muted' }, m.trustFiles) : null,
    c.files.length ? h('ul', { class: 'hooktrust-files' }, ...c.files.map((f) => h('li', {}, h('code', {}, f)))) : null,
    ...c.notes.map((n) => h('p', { class: 'muted' }, n)),
    h(
      'div',
      { class: 'hooktrust-actions' },
      canConfirm ? h('button', { class: 'primary', disabled: st.trustBusy, onclick: () => act.trustConfirmConv(c.hash) }, m.convConfirm) : null,
      c.state === 'trusted' ? h('button', { disabled: st.trustBusy, onclick: () => act.trustRevokeConv() }, m.convRevoke) : null,
    ),
    st.trustError ? h('p', { class: 'err' }, m.trustFailed(st.trustError)) : null,
  );
}

/** 「このリポジトリのファイルを、レビューに使う」。確認するものが無いときは、何も出さない。確認は、画面に見せた内容（ハッシュ）に対してだけ記録される。 */
export function trustSection(st: HookUiState, act: Pick<HookActions, 'trustConfirm' | 'trustRevoke'>, lang: Lang = getAppLang()): HTMLElement | null {
  const m = msg(lang).hookUi;
  const t = st.trust;
  // 確認の状態を読めなかったとき: 確認が済んでいるか分からないので、「確認するものなし」とは見せず、読めなかったことを、画面に出す
  if (!t && st.trustLoadError) {
    return h('div', { class: 'hooktrust hooktrust-unreadable' }, h('h4', {}, m.trustTitle), h('p', { class: 'err' }, m.trustLoadFailed(st.trustLoadError)));
  }
  if (!t || t.state === 'no-files') return null;
  const canConfirm = t.state === 'never-confirmed' || t.state === 'changed';
  return h(
    'div',
    { class: `hooktrust hooktrust-${t.state}` },
    h('h4', {}, m.trustTitle),
    h('p', { class: 'muted' }, m.trustDesc),
    h('p', { class: 'muted' }, m.trustKinds),
    h('p', { class: t.state === 'trusted' ? 'muted' : 'err' }, trustStateText(t, m)),
    h('div', { class: 'muted' }, m.trustFiles),
    h('ul', { class: 'hooktrust-files' }, ...t.files.map((f) => h('li', {}, h('code', {}, f)))),
    ...(t.state === 'unreadable' ? t.notes.map((n) => h('p', { class: 'err' }, n)) : []),
    h(
      'div',
      { class: 'hooktrust-actions' },
      canConfirm ? h('button', { class: 'primary', disabled: st.trustBusy, onclick: () => act.trustConfirm(t.hash) }, m.trustConfirm) : null,
      t.state === 'trusted' ? h('button', { disabled: st.trustBusy, onclick: () => act.trustRevoke() }, m.trustRevoke) : null,
    ),
    st.trustError ? h('p', { class: 'err' }, m.trustFailed(st.trustError)) : null,
  );
}

export function hookSection(st: HookUiState, repoSelected: boolean, recipes: Recipe[], act: HookActions, lang: Lang = getAppLang()): HTMLElement {
  const m = msg(lang).hookUi;
  const head = [h('h3', {}, m.title), h('p', { class: 'muted' }, m.desc)];
  if (!repoSelected) return h('section', { class: 'sgroup hookview' }, ...head, h('p', { class: 'muted' }, m.noRepo));
  const s = st.status;
  if (!s && (st.error || st.loadError)) return h('section', { class: 'sgroup hookview' }, ...head, h('p', { class: 'err' }, m.failed(st.error || st.loadError)));
  if (!s) return h('section', { class: 'sgroup hookview' }, ...head, h('p', { class: 'muted' }, m.loading));

  const chosen = currentRecipes(st);
  const options = selectableRecipes(recipes);
  const pickOf = (id: string, on: boolean): string[] => (on ? [...chosen.filter((x) => x !== id), id] : chosen.filter((x) => x !== id));

  // 種類ごと（コード・Terraform・文書・その他）に、見出しと「すべて選ぶ／すべて外す」を付ける。
  // 中は 1 行に 1 つ（チェック・名前・id）。幅に応じて、2〜3 列の格子に並ぶ
  const locked = trustLocked(st);
  // 確認が済むまで: リポジトリにしかない観点は、使われないので、選べない。組み込みを上書きした観点は、組み込みで走るので、選べるが、印を付ける
  const onlyRepo = (r: Recipe): boolean => locked && r.source !== 'builtin' && groupOf(r) === 'other';
  const overrides = (r: Recipe): boolean => locked && r.source !== 'builtin' && groupOf(r) !== 'other';
  // 規約ファイルの確認が済むまで（または、規約ファイルが無いあいだ）、観点 conventions は選べない
  const convBlock = conventionsBlock(st);
  const convLocked = (r: Recipe): boolean => r.id === CONVENTIONS_ID && convBlock !== null;
  const lockedRow = (r: Recipe): boolean => onlyRepo(r) || convLocked(r);
  const recipeRow = (r: Recipe): HTMLElement =>
    h(
      'label',
      { class: `hookrecipe${lockedRow(r) ? ' hookrecipe-locked' : ''}`, ...(convLocked(r) ? { title: convBlock === 'none' ? m.convBadgeNoneTitle : m.convBadgeTitle } : onlyRepo(r) ? { title: m.trustBadgeTitle } : overrides(r) ? { title: m.trustOverrideBadgeTitle } : {}) },
      h('input', {
        type: 'checkbox',
        disabled: st.busy || lockedRow(r),
        ...(chosen.includes(r.id) ? { checked: true } : {}),
        onchange: (e: Event) => act.pick(pickOf(r.id, (e.target as HTMLInputElement).checked)),
      }),
      h(
        'span',
        { class: 'hookrecipe-title' },
        r.title,
        r.needs_spec && r.id !== CONVENTIONS_ID ? h('span', { class: 'hookrecipe-badge' }, m.needsSpecBadge) : null,
        convLocked(r) ? h('span', { class: 'hookrecipe-badge hookrecipe-badge-warn' }, convBlock === 'none' ? m.convBadgeNone : m.convBadge) : null,
        onlyRepo(r) ? h('span', { class: 'hookrecipe-badge hookrecipe-badge-warn' }, m.trustBadge) : null,
        overrides(r) ? h('span', { class: 'hookrecipe-badge hookrecipe-badge-warn' }, m.trustOverrideBadge) : null,
      ),
      h('code', { class: 'hookrecipe-id' }, r.id),
    );
  const groupTexts: Record<RecipeGroupKey, { label: string; desc: string }> = {
    code: { label: m.groupCode, desc: m.groupCodeDesc },
    targeted: { label: m.groupTargeted, desc: m.groupTargetedDesc },
    tf: { label: m.groupTf, desc: m.groupTfDesc },
    doc: { label: m.groupDoc, desc: m.groupDocDesc },
    other: { label: m.groupOther, desc: m.groupOtherDesc },
  };
  // このリポジトリのファイルの確認は、それで使えるようになる観点（「このリポジトリ・自分で足した観点」）の、すぐ上に置く。
  // 観点が 1 つも出ていなくても（注意書きだけがあるとき）、確認の欄は、観点の一覧の末尾に出す
  const trustBox = trustSection(st, act, lang);
  const convBox = conventionsSection(st, act, lang);
  const groups = options.length ? groupedRecipes(options) : [];
  const trustInGroup = groups.some((g) => g.key === 'other');
  const boxes = groups.length
    ? groups.map((g) => {
        // 選んだときだけ走る観点（conventions・対象を絞ったセキュリティ）は、「すべて選ぶ」に含めない。コミットのたびに走るので、1 つずつ選ぶ
        const ids = g.items.filter((r) => !onlyRepo(r) && !isSelectOnly(r)).map((r) => r.id);
        // 件数と「すべて外す」は、その種類が選んだときだけの観点だけでできている（対象を絞ったセキュリティ）ときは、その観点を数える・外す
        const shown = ids.length > 0 ? ids : g.items.filter((r) => !onlyRepo(r) && r.id !== CONVENTIONS_ID).map((r) => r.id);
        const picked = shown.filter((id) => chosen.includes(id)).length;
        const t = groupTexts[g.key];
        return h(
          'section',
          { class: `hookgroup hookgroup-${g.key}` },
          g.key === 'other' ? trustBox : null,
          g.key === 'code' && g.items.some((r) => r.id === CONVENTIONS_ID) ? convBox : null,
          h(
            'div',
            { class: 'hookgroup-head' },
            h('strong', {}, t.label),
            h('span', { class: 'muted' }, m.groupCount(picked, shown.length)),
            h('span', { class: 'spacer' }),
            h('button', { class: 'small', disabled: st.busy || ids.length === 0 || ids.every((id) => chosen.includes(id)), onclick: () => act.pick([...chosen, ...ids.filter((id) => !chosen.includes(id))]) }, m.selectAll),
            h('button', { class: 'small', disabled: st.busy || picked === 0, onclick: () => act.pick(chosen.filter((id) => !shown.includes(id))) }, m.clearAll),
          ),
          h('p', { class: 'muted hookgroup-desc' }, t.desc),
          h('div', { class: 'hookgrid' }, ...g.items.map(recipeRow)),
        );
      })
    : [h('p', { class: 'muted' }, m.noRecipes)];
  if (!trustInGroup && trustBox) boxes.push(h('section', { class: 'hookgroup hookgroup-trust' }, trustBox));

  // 設計書の入力欄。打つたびに画面を作り直さない。打った値は状態に入れておき、ボタンを押したときに読む
  const specInput = h('textarea', { class: 'sinput hookspec', placeholder: m.specPlaceholder, disabled: st.busy, spellcheck: 'false' });
  specInput.rows = 3;
  specInput.value = st.specDraft ?? specsToText(s);
  specInput.addEventListener('input', () => {
    st.specDraft = specInput.value;
  });
  const specNow = (): string[] => parseSpecLines(specInput.value);
  // 設計書フォルダ（リポジトリの外）の設計書。フォルダそのものは、設計書の指定の画面で、リポジトリごとに選ぶ
  const extSpecInput = h('textarea', { class: 'sinput hookspec hookextspec', placeholder: m.extSpecPlaceholder, disabled: st.busy, spellcheck: 'false' });
  extSpecInput.rows = 3;
  extSpecInput.value = st.extSpecDraft ?? s.ext_specs.join('\n');
  extSpecInput.addEventListener('input', () => {
    st.extSpecDraft = extSpecInput.value;
  });
  const extSpecNow = (): string[] => parseSpecLines(extSpecInput.value);

  // ON/OFF は、状態の行のスイッチ。切り替えると、その場で反映する（ON にするときは、いまの観点と設計書も、一緒に保存する）。
  // ON にできない理由があるとき（mrcr が無い・フックを置けない、など）は、押せない。OFF にするのは、いつでもできる
  const block = enableBlock(st);
  const sw = h('input', {
    type: 'checkbox',
    role: 'switch',
    'aria-label': m.switchLabel,
    title: s.enabled ? m.disable : m.enable,
    disabled: s.enabled ? st.busy : block !== null,
    ...(s.enabled ? { checked: true } : {}),
    onchange: () => act.toggle(!s.enabled, chosen, specNow(), extSpecNow()),
  });
  const toggle = h('label', { class: 'switch' }, sw, h('span', { class: 'slider' }));
  // 「保存する」は、状態の行（ON の隣）に置く。ON のときだけ。OFF のときは、ON にするときに保存される
  const saveBtn = s.enabled
    ? h('button', { class: 'primary hooksave', disabled: st.busy || chosen.length === 0, onclick: () => act.save(chosen, specNow(), extSpecNow()) }, m.saveRecipes)
    : null;

  return h(
    'section',
    { class: 'sgroup hookview' },
    ...head,
    h('div', { class: 'hookstate' }, toggle, h('strong', {}, s.enabled ? m.stateOn : m.stateOff), st.busy ? h('span', { class: 'muted' }, m.busy) : null, saveBtn),
    h('p', { class: 'muted' }, s.installed ? m.installedYes : m.installedNo),
    ...cliLines(s, m),
    s.blocked ? h('p', { class: 'err' }, m.blocked(s.blocked)) : null,
    s.target_missing ? h('p', { class: 'err' }, m.targetMissing) : null,
    h('div', { class: 'hookrecipes' }, h('h4', {}, m.recipesLabel), h('p', { class: 'muted' }, m.recipesIntro), ...boxes, h('p', { class: 'muted' }, m.recipesNote)),
    h('div', { class: 'hookspecbox' }, h('h4', {}, m.specLabel), specInput, h('p', { class: 'muted' }, m.specHint)),
    h('div', { class: 'hookspecbox hookextspecbox' }, h('h4', {}, m.extSpecLabel), extSpecInput, h('p', { class: 'muted' }, m.extSpecHint)),
    st.error ? h('p', { class: 'err' }, m.failed(st.error)) : null,
    st.loadError ? h('p', { class: 'err' }, m.refreshFailed(st.loadError)) : null,
    h('p', { class: 'muted' }, m.costNote),
    h('p', { class: 'muted' }, m.keyNote),
  );
}
