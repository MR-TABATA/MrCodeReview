import { h } from './dom';
import { icon } from './icons';
import { countsLine } from './historyview';
import { msg, type Lang } from './i18n';
import type { TriageCounts } from './types';

/** まとめて実行した結果の 1 つ（観点ごと）。 */
export interface BatchItem {
  /** 保存したレビューの id。失敗・中止で、結果が無いときは、無い */
  reviewId?: string;
  /** 画面に出す名前（観点名 ＋ 丸数字）。 */
  name: string;
  findings: number | null;
  /** 仕分けの「未」＋「判断待ち」（あなたの手が要る指摘） */
  todo: number | null;
  /** 仕分けの内訳（全体の合計に使う）。読めないときは null */
  counts?: TriageCounts | null;
  /** 履歴から消えた（件数を読み直したら、返ってこなかった） */
  removed?: boolean;
  ok: boolean;
  stopped: boolean;
}

/**
 * まとめて実行が終わったあとの、結果の帯。「どこへ行けばいいか」を、示す。
 * - 見出し: 何件が終わったか・指摘の合計
 * - 観点ごとの結果（押すと、下の結果が、その観点に切り替わる）
 * - 「履歴・ログで見る」
 */
export function batchResultsBar(
  items: BatchItem[],
  summary: string,
  selectedId: string | null,
  /** 件数を更新できなかった理由（前の数字のまま）。無ければ、空 */
  updateError: string,
  acts: { select: (reviewId: string) => void; openHistory: () => void; dismiss: () => void },
  lang: Lang,
): HTMLElement {
  const m = msg(lang).mainUi.batchResults;
  const total = items.reduce((a, i) => a + (i.findings ?? 0), 0);
  // 全体の残り（観点をまたいだ合計）。報告・仕分けの進みに、合わせて、自動で更新される
  const sum = { open: 0, pending: 0, done: 0, wait: 0, dismiss: 0 };
  let known = 0;
  for (const i of items) {
    if (!i.counts) continue;
    known += 1;
    sum.open += i.counts.open;
    sum.pending += i.counts.pending ?? 0;
    sum.done += i.counts.done;
    sum.wait += i.counts.wait;
    sum.dismiss += i.counts.dismiss;
  }
  return h(
    'section',
    { class: 'bresults', 'aria-label': m.heading(items.length) },
    h(
      'div',
      { class: 'bresults-head' },
      h('div', {}, h('strong', {}, m.heading(items.length)), h('span', { class: 'muted bresults-sum' }, ` ${summary} ・ ${m.totalFindings(total)}`)),
      h(
        'div',
        { class: 'bresults-acts' },
        h('button', { class: 'hbtn bresults-history', type: 'button', onclick: acts.openHistory, title: m.openHistoryTitle }, h('span', { class: 'hbtn-ic' }, icon('arrow-left', 12)), m.openHistory),
        h('button', { class: 'hbtn bresults-close', type: 'button', onclick: acts.dismiss, title: m.dismissTitle, 'aria-label': m.dismissTitle }, h('span', { class: 'hbtn-ic' }, icon('x', 12)), m.dismiss),
      ),
    ),
    updateError ? h('p', { class: 'err bresults-error', role: 'status' }, m.updateFailed(updateError)) : null,
    // 全体の残り: 未・判断待ち・済み・待ち・無視（観点をまたいだ合計）。件数を読めた観点が、1 つも無いときは、出さない
    known > 0 ? h('div', { class: 'bresults-total' }, h('span', { class: 'muted' }, m.remaining), countsLine(sum, lang)) : null,
    h(
      'div',
      { class: 'bresults-list', role: 'group', 'aria-label': m.listLabel },
      ...items.map((i) => {
        const on = !!i.reviewId && i.reviewId === selectedId;
        const text = h(
          'span',
          { class: 'bres-txt' },
          h('span', { class: 'bres-name' }, i.name),
          i.reviewId
            ? h('span', { class: 'bres-n' }, i.findings === null ? m.findingsUnknown : m.findingsCount(i.findings))
            : h('span', { class: `bres-n ${i.removed || i.stopped ? 'muted' : 'bad'}` }, i.removed ? m.removed : i.stopped ? m.stopped : m.failed),
          i.todo ? h('span', { class: 'bres-todo', title: m.todoTitle }, m.todo(i.todo)) : null,
        );
        return i.reviewId
          ? h('button', { class: `bres${on ? ' on' : ''}`, type: 'button', 'aria-pressed': String(on), onclick: () => acts.select(i.reviewId as string) }, text)
          : h('span', { class: 'bres bres-none' }, text);
      }),
    ),
  );
}
