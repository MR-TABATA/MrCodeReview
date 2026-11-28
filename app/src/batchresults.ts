import { h } from './dom';
import { icon } from './icons';
import { msg, type Lang } from './i18n';

/** まとめて実行した結果の 1 つ（観点ごと）。 */
export interface BatchItem {
  /** 保存したレビューの id。失敗・中止で、結果が無いときは、無い */
  reviewId?: string;
  /** 画面に出す名前（観点名 ＋ 丸数字）。 */
  name: string;
  findings: number | null;
  /** 仕分けの「未」＋「判断待ち」（あなたの手が要る指摘） */
  todo: number | null;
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
  acts: { select: (reviewId: string) => void; openHistory: () => void; dismiss: () => void },
  lang: Lang,
): HTMLElement {
  const m = msg(lang).mainUi.batchResults;
  const total = items.reduce((a, i) => a + (i.findings ?? 0), 0);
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
            : h('span', { class: `bres-n ${i.stopped ? 'muted' : 'bad'}` }, i.stopped ? m.stopped : m.failed),
          i.todo ? h('span', { class: 'bres-todo', title: m.todoTitle }, m.todo(i.todo)) : null,
        );
        return i.reviewId
          ? h('button', { class: `bres${on ? ' on' : ''}`, type: 'button', 'aria-pressed': String(on), onclick: () => acts.select(i.reviewId as string) }, text)
          : h('span', { class: 'bres bres-none' }, text);
      }),
    ),
  );
}
