// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { aggregateAspects } from './aspectstats';
import { aspectsPanel, sortByProblem, type RepoRecipes } from './aspectsview';

const rev = (title: string, findings: number, counts: { open: number; done: number; wait: number; dismiss: number } | null) => ({
  id: Math.random().toString(), created_at: 1, repo: '/r', recipe_title: title, provider_label: 'p', findings, verified: 0, total_tokens: null, failed: false, counts,
});

const noRepo: RepoRecipes = { report: null, error: '', openError: '', onOpen: vi.fn(), onRecheck: vi.fn() };
const report = (recipes: RepoRecipes['report'] extends infer R ? (R extends { recipes: infer X } ? X : never) : never) => ({
  dir: '/r/.mrcodereview/recipes', checked: recipes.length,
  errors: recipes.flatMap((r) => r.issues).filter((i) => i.level === 'error').length,
  warnings: recipes.flatMap((r) => r.issues).filter((i) => i.level === 'warning').length, recipes,
});

describe('観点のページ', () => {
  it('空なら、案内だけ', () => {
    const el = aspectsPanel(aggregateAspects([]), 0, 'ja', new Set(), vi.fn(), noRepo);
    expect(el.textContent).toContain('まだレビューがありません');
    expect(el.querySelector('.aspect-table')).toBeNull();
  });

  it('カード 4 枚・観点ごとの行・対象件数を出す。無視の割合が出せないときは「−」', () => {
    const stats = aggregateAspects([rev('潜在バグ', 3, { open: 3, done: 0, wait: 0, dismiss: 0 })]);
    const el = aspectsPanel(stats, 1, 'ja', new Set(), vi.fn(), noRepo);
    expect(el.querySelectorAll('.aspect-card').length).toBe(4);
    expect(el.querySelectorAll('.aspect-row[data-aspect]').length).toBe(1);
    expect(el.querySelector('.aspect-row[data-aspect] .aspect-num[title]')!.textContent).toBe('−');
    expect(el.querySelector('.aspects-scope')!.textContent).toContain('1 件');
    expect(el.querySelector('.aspects-unreadable')).toBeNull();
  });

  it('「履歴」を押すと、観点名が渡る。tool 型には印、読めない内訳があれば注記', () => {
    const stats = aggregateAspects([rev('潜在バグ', 3, null)]);
    const on = vi.fn();
    const el = aspectsPanel(stats, 1, 'ja', new Set(['潜在バグ']), on, noRepo);
    (el.querySelector('.aspect-hist') as HTMLElement).click();
    expect(on).toHaveBeenCalledWith('潜在バグ');
    expect(el.querySelector('.badge')!.textContent).toBe('Tool');
    expect(el.querySelector('.aspects-unreadable')).not.toBeNull();
  });

  it('判断の内訳の見出しに、色の凡例（未・判断待ち・済み・待ち・無視）を添える。失敗した実行があっても、「失敗 n」の添え書きは出さない', () => {
    const failed = { ...rev('潜在バグ', 0, null), failed: true };
    const stats = aggregateAspects([failed, rev('潜在バグ', 3, { open: 3, done: 0, wait: 0, dismiss: 0 })]);
    const el = aspectsPanel(stats, 2, 'ja', new Set(), vi.fn(), noRepo);
    const head = el.querySelector('.aspect-bar-head')!;
    expect(head.querySelector('span')?.textContent).toBe('判断の内訳');
    expect([...head.querySelectorAll('.aspect-legend-item')].map((i) => i.textContent)).toEqual(['未', '判断待ち', '済み', '待ち', '無視']);
    expect(el.textContent).not.toContain('失敗 1');
    expect(el.querySelector('.aspect-failed')).toBeNull();
    // 実行の回数には、数える（走ったので）
    expect(stats.rows.find((r) => r.title === '潜在バグ')?.runs).toBe(2);
  });

  describe('このリポジトリの観点', () => {
    const items = [
      { id: 'mine', file: 'mine.md', issues: [] },
      { id: 'broken', file: 'Broken.md', issues: [
        { level: 'error' as const, code: 'empty_body', message: '本文が空です' },
        { level: 'warning' as const, code: 'no_title', message: 'タイトルがありません' },
      ] },
    ];

    it('エラーあり → 警告だけ → 問題なしの順に並べ、同じ段の中では元の順を保つ。元の配列は変えない', () => {
      const mk = (id: string, ...levels: Array<'error' | 'warning'>) => ({ id, file: `${id}.md`, issues: levels.map((level) => ({ level, code: 'x', message: 'm' })) });
      const input = [mk('a'), mk('b', 'warning'), mk('c', 'error'), mk('d', 'warning', 'error'), mk('e', 'warning'), mk('f')];
      expect(sortByProblem(input).map((i) => i.id)).toEqual(['c', 'd', 'b', 'e', 'a', 'f']);
      expect(input.map((i) => i.id)).toEqual(['a', 'b', 'c', 'd', 'e', 'f']);
      const el = aspectsPanel(aggregateAspects([]), 0, 'ja', new Set(), vi.fn(), { ...noRepo, report: report(items) });
      expect([...el.querySelectorAll('.rrecipe-row')].map((r) => r.getAttribute('data-recipe-file'))).toEqual(['Broken.md', 'mine.md']);
    });

    it('観点も失敗も無ければ、節を出さない', () => {
      const el = aspectsPanel(aggregateAspects([]), 0, 'ja', new Set(), vi.fn(), { ...noRepo, report: report([]) });
      expect(el.querySelector('.rrecipes')).toBeNull();
    });

    it('観点ごとに、問題なし／エラー・警告の件数と、各問題の文面を出す。統計が空でも出る', () => {
      const el = aspectsPanel(aggregateAspects([]), 0, 'ja', new Set(), vi.fn(), { ...noRepo, report: report(items) });
      const rows = el.querySelectorAll('.rrecipe-row');
      expect(rows.length).toBe(2);
      // 並びは、エラーあり → 問題なし（この例では、broken が先）
      expect(rows[1].textContent).toContain('問題なし');
      expect(rows[0].querySelector('.rrecipe-err')!.textContent).toBe('エラー 1');
      expect(rows[0].querySelector('.rrecipe-warn')!.textContent).toBe('警告 1');
      expect([...rows[0].querySelectorAll('.rrecipe-issue')].map((p) => p.textContent)).toEqual(['本文が空です', 'タイトルがありません']);
      expect(rows[0].querySelector('.rrecipe-file')!.textContent).toBe('Broken.md'); // id と違うファイル名は添える
      expect(rows[1].querySelector('.rrecipe-file')).toBeNull();
      expect(el.textContent).toContain('まだレビューがありません');
    });

    it('「編集」と「Finder で開く」は、ファイル名と、Finder かどうかを渡す。「もう一度検査」も呼べる', () => {
      const onOpen = vi.fn();
      const onRecheck = vi.fn();
      const el = aspectsPanel(aggregateAspects([]), 0, 'ja', new Set(), vi.fn(), { ...noRepo, report: report(items), onOpen, onRecheck });
      const btns = el.querySelectorAll('.rrecipe-row')[0].querySelectorAll('.rrecipe-btn');
      (btns[0] as HTMLElement).click();
      (btns[1] as HTMLElement).click();
      expect(onOpen.mock.calls).toEqual([['Broken.md', false], ['Broken.md', true]]);
      expect(btns[0].textContent).toBe('編集');
      expect(btns[1].textContent).toBe('Finder で開く');
      (el.querySelector('.rrecipes-title .rrecipe-btn') as HTMLElement).click();
      expect(onRecheck).toHaveBeenCalledTimes(1);
    });

    it('検査に失敗したときは、理由を出す（観点が 0 件でも、節は出る）。開けなかった理由も出る。英語にもなる', () => {
      const el = aspectsPanel(aggregateAspects([]), 0, 'ja', new Set(), vi.fn(), { ...noRepo, error: 'boom', openError: 'nope' });
      expect(el.querySelector('.rrecipes')!.textContent).toContain('観点を検査できませんでした: boom');
      expect(el.querySelector('.rrecipes')!.textContent).toContain('ファイルを開けませんでした: nope');
      const en = aspectsPanel(aggregateAspects([]), 0, 'en', new Set(), vi.fn(), { ...noRepo, report: report(items) });
      expect(en.querySelector('.rrecipe-err')!.textContent).toBe('1 error');
      // 先頭は「Check again」、続けて、各観点の「Edit」「Show in Finder」
      expect([...en.querySelectorAll('.rrecipe-btn')].slice(0, 3).map((b) => b.textContent)).toEqual(['Check again', 'Edit', 'Show in Finder']);
    });
  });
});
