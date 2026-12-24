// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { relatedSection } from './relatedview';
import type { Related } from './types';

const rel = (over: Partial<Related>): Related => ({ names: [], snippets: [], notes: [], ...over });

describe('送った関連コード', () => {
  it('一部だけ送った名前は件数を出し、1 行だけの使用箇所を名前ごとにまとめる', () => {
    const line = (name: string, n: number) => ({ name, file: `${name}.ts`, line: n, text: `${name}(${n})` });
    const el = relatedSection(
      rel({
        names: [
          { name: 'getPrice', why: 'w', hits: 10, status: 'sent', shown: 7 },
          { name: 'getFee', why: 'w', hits: 1, status: 'sent', shown: 1 },
        ],
        snippets: Array.from({ length: 5 }, (_, i) => ({ name: 'getPrice', file: 'a.ts', start: i, end: i, text: 'x' })),
        lines: [line('getPrice', 3), line('getFee', 9), line('getPrice', 4)],
      }),
    )!;
    const items = [...el.querySelectorAll('li')].map((x) => x.textContent ?? '');
    expect(items[0]).toContain('7 か所だけ送った');
    expect(items[1]).toContain('（送った）');
    const groups = [...el.querySelectorAll('details')].slice(5).map((d) => [d.querySelector('summary')?.textContent, d.querySelector('pre')?.textContent]);
    expect(groups).toEqual([
      ['getPrice: ほかの使用箇所 2 か所（その行だけ）', 'getPrice.ts:3 | getPrice(3)\ngetPrice.ts:4 | getPrice(4)'],
      ['getFee: ほかの使用箇所 1 か所（その行だけ）', 'getFee.ts:9 | getFee(9)'],
    ]);
    expect(el.querySelector('h3')?.textContent).toContain('8 か所');
  });

  it('送った数の無い古い記録は「送った」と出て、落ちない', () => {
    const el = relatedSection(rel({ names: [{ name: 'getPrice', why: 'w', hits: 10, status: 'sent' }] }))!;
    expect(el.querySelector('li')?.textContent).toContain('（送った）');
    expect(relatedSection(null)).toBeNull();
  });
});
