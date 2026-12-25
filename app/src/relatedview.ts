import { h } from './dom';
import { ut } from './uitext';
import type { Related } from './types';

const relatedStatus = (status: string): string => ({ sent: ut().app.relSent, none: ut().app.relNone, too_many: ut().app.relTooMany, budget: ut().app.relBudget } as Record<string, string>)[status] ?? status;

/** 送った関連コードの件数（前後つきの抜粋と、1 行だけの使用箇所の合計）。 */
export const relatedCount = (rel: Related): number => rel.snippets.length + (rel.lines?.length ?? 0);

/** 送った関連コード（差分に出ていない使用箇所）。何を根拠に見たのかを、あとから確かめられる。 */
export function relatedSection(rel: Related | null): HTMLElement | null {
  if (!rel) return null;
  const lines = rel.lines ?? [];
  const sent = relatedCount(rel);
  const statusOf = (n: Related['names'][number]): string =>
    n.status === 'sent' && n.shown != null && n.shown < n.hits ? ut().app.relPartial(n.shown) : relatedStatus(n.status);
  return h(
    'div',
    {},
    h('h3', {}, ut().app.relatedH(sent)),
    h('p', { class: 'note' }, ut().app.relatedNote),
    h(
      'ul',
      { class: 'files' },
      ...rel.names.map((n) =>
        h('li', {}, h('code', {}, n.name), ut().app.relatedName(n.why, n.hits, statusOf(n))),
      ),
    ),
    ...rel.snippets.map((s) =>
      h('details', {}, h('summary', {}, ut().app.snippetSummary(s.name, s.file, s.start, s.end)), h('pre', { class: 'prompt' }, s.text)),
    ),
    ...rel.names
      .map((n) => ({ name: n.name, own: lines.filter((l) => l.name === n.name) }))
      .filter((g) => g.own.length > 0)
      .map((g) =>
        h('details', {}, h('summary', {}, ut().app.linesSummary(g.name, g.own.length)), h('pre', { class: 'prompt' }, g.own.map((l) => `${l.file}:${l.line} | ${l.text}`).join('\n'))),
      ),
  );
}
