// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { batchResultsBar, type BatchItem } from './batchresults';

const items: BatchItem[] = [
  { reviewId: 'a', name: '潜在バグ ⑬', findings: 3, todo: 2, ok: true, stopped: false },
  { reviewId: 'b', name: '例外処理 ⑪', findings: 0, todo: 0, ok: true, stopped: false },
  { name: 'セキュリティ', findings: null, todo: null, ok: false, stopped: false },
  { name: 'パフォーマンス', findings: null, todo: null, ok: false, stopped: true },
];

describe('まとめて実行の結果の帯', () => {
  it('見出し（何観点が終わったか）・概要・指摘の合計・観点ごとの結果・「履歴・ログで見る」を出す', () => {
    const el = batchResultsBar(items, '4 件中 2 件成功・1 件失敗・1 件は、中止して実行せず', 'a', '', { select: vi.fn(), openHistory: vi.fn(), dismiss: vi.fn() }, 'ja');
    expect(el.querySelector('.bresults-head strong')?.textContent).toBe('4 観点の実行が、終わりました');
    expect(el.querySelector('.bresults-sum')?.textContent).toContain('指摘は、合わせて 3 件');
    expect(el.querySelector('.bresults-history')?.textContent).toBe('履歴・ログで見る');
    const rows = [...el.querySelectorAll('.bres')].map((b) => b.textContent);
    expect(rows).toEqual(['潜在バグ ⑬指摘 3 件未 2', '例外処理 ⑪指摘 0 件', 'セキュリティ失敗', 'パフォーマンス中止']);
  });

  it('結果のある観点は、押せる（いま開いているものは、押された状態）。失敗・中止は、押せない', () => {
    const select = vi.fn();
    const el = batchResultsBar(items, '', 'a', '', { select, openHistory: vi.fn(), dismiss: vi.fn() }, 'ja');
    const btns = [...el.querySelectorAll('button.bres')] as HTMLElement[];
    expect(btns.length).toBe(2);
    expect(btns.map((b) => b.classList.contains('on'))).toEqual([true, false]);
    expect(btns[0].getAttribute('aria-pressed')).toBe('true');
    btns[1].click();
    expect(select).toHaveBeenCalledExactlyOnceWith('b');
    expect(el.querySelectorAll('span.bres-none').length).toBe(2);
  });

  it('「履歴・ログで見る」を押すと、openHistory が呼ばれる', () => {
    const openHistory = vi.fn();
    const el = batchResultsBar(items, '', null, '', { select: vi.fn(), openHistory, dismiss: vi.fn() }, 'ja');
    (el.querySelector('.bresults-history') as HTMLElement).click();
    expect(openHistory).toHaveBeenCalledTimes(1);
  });

  it('「閉じる」を押すと、dismiss が呼ばれる', () => {
    const dismiss = vi.fn();
    const el = batchResultsBar(items, '', null, '', { select: vi.fn(), openHistory: vi.fn(), dismiss }, 'ja');
    (el.querySelector('.bresults-close') as HTMLElement).click();
    expect(dismiss).toHaveBeenCalledTimes(1);
  });

  it('件数が分からないとき（履歴の一覧に、その結果が無い）は、「指摘 0 件」ではなく、「指摘 —」。英語は「findings —」', () => {
    const unknown: BatchItem[] = [{ reviewId: 'x', name: '潜在バグ ⑬', findings: null, todo: null, ok: true, stopped: false }];
    const el = batchResultsBar(unknown, '', null, '', { select: vi.fn(), openHistory: vi.fn(), dismiss: vi.fn() }, 'ja');
    expect(el.querySelector('.bres-n')?.textContent).toBe('指摘 —');
    expect(el.querySelector('.bres-todo')).toBeNull();
    expect(batchResultsBar(unknown, '', null, '', { select: vi.fn(), openHistory: vi.fn(), dismiss: vi.fn() }, 'en').querySelector('.bres-n')?.textContent).toBe('findings —');
  });

  it('全体の状況（観点をまたいだ合計）を出す。件数を読めた観点が 1 つも無いときは、出さない', () => {
    const withCounts: BatchItem[] = [
      { reviewId: 'a', name: '潜在バグ ⑬', findings: 3, todo: 2, counts: { open: 1, pending: 1, done: 1, wait: 0, dismiss: 0 }, ok: true, stopped: false },
      { reviewId: 'b', name: '例外処理 ⑪', findings: 2, todo: 0, counts: { open: 0, pending: 0, done: 1, wait: 1, dismiss: 0 }, ok: true, stopped: false },
      { name: 'セキュリティ', findings: null, todo: null, counts: null, ok: false, stopped: false },
    ];
    const el = batchResultsBar(withCounts, '', null, '', { select: vi.fn(), openHistory: vi.fn(), dismiss: vi.fn() }, 'ja');
    expect(el.querySelector('.bresults-total .muted')?.textContent).toBe('全体の状況');
    expect([...el.querySelectorAll('.bresults-total .hc')].map((c) => c.textContent)).toEqual(['未 1 件', '判断待ち 1 件', '済み 2 件', '待ち 1 件', '無視 0 件']);
    const none = batchResultsBar([{ name: 'x', findings: null, todo: null, ok: false, stopped: false }], '', null, '', { select: vi.fn(), openHistory: vi.fn(), dismiss: vi.fn() }, 'ja');
    expect(none.querySelector('.bresults-total')).toBeNull();
  });
});
