import { readmeEn, readmeJa } from 'virtual:mrcr-readme';
import { describe, expect, it } from 'vitest';
import { firstLineOf, guideBlocks, guideGroupOf, guideModel, parseReadmeSections } from './aspectguide';
import type { Recipe } from './types';

const r = (id: string, source: 'builtin' | 'repo' = 'builtin'): Recipe => ({ id, title: id, source, prompt: '', kind: 'llm' });

describe('guideBlocks（本文から「何を見るか」を取り出す）', () => {
  it('役割の文のあと、「守ること」の前まで。見出しの行・先頭の # 見出し・役割の文・守ること以降は出さない', () => {
    const b = guideBlocks('# 題\n\nあなたはレビュアーです。\n差分を見ます。\n\n見る観点:\n- 一つ目\n- 二つ目\n\n守ること:\n- 規則\n- `severity`:\n  - `high`: 重い\n');
    expect(b).toEqual([
      { kind: 'li', text: '一つ目', depth: 0 },
      { kind: 'li', text: '二つ目', depth: 0 },
    ]);
  });

  it('見出しが無い観点（doc-*）も、役割の文のあとから「守ること」の前までを出す', () => {
    const b = guideBlocks('# 文書の核\n役割の文。\n\n- 核は何か\n- 要るのか\n\n守ること:\n- 規則\n');
    expect(b?.map((x) => x.kind === 'li' && x.text)).toEqual(['核は何か', '要るのか']);
  });

  it('英語の Focus Areas: / Rules: / Strict Rules: も同じに扱う', () => {
    expect(guideBlocks('# Spec\nYou review.\n\nFocus Areas:\n- a\n\nStrict Rules:\n- r\n')?.length).toBe(1);
    expect(guideBlocks('# X\nYou review.\n\nReview angles:\n- a\n- b\n\nRules:\n- r\n')?.length).toBe(2);
  });

  it('独自の節（builder-check の「挙げる質問の条件:」）は小見出しにして、箇条書きを残す', () => {
    const b = guideBlocks('# 計画前\n役割。\n\n挙げる質問の条件（すべてを満たすものだけ）:\n- 条件 A\n\n挙げないもの:\n- 不要\n\n守ること:\n- r\n');
    expect(b?.map((x) => x.kind)).toEqual(['h', 'li', 'h', 'li']);
  });

  it('HTML コメント（<!-- spec --> など）は出さない。入れ子の箇条書きは深さを持つ', () => {
    const b = guideBlocks('# T\n役割。\n\n見る観点:\n- 親\n  - 子\n<!-- spec -->\n守ること:\n- r\n');
    expect(b).toEqual([
      { kind: 'li', text: '親', depth: 0 },
      { kind: 'li', text: '子', depth: 1 },
    ]);
  });

  it('取り出せなければ null（「守ること」が先頭・本文が見出しだけ・空）', () => {
    expect(guideBlocks('# T\n役割。\n\n守ること:\n- r\n')).toBeNull();
    expect(guideBlocks('# T\n')).toBeNull();
    expect(guideBlocks('')).toBeNull();
  });

  it('自作の観点で、役割の文が無く、いきなり箇条書きでも、その箇条書きを出す', () => {
    expect(guideBlocks('# 自作\n- 見るもの A\n- 見るもの B\n')?.length).toBe(2);
  });
});

describe('firstLineOf', () => {
  it('見出し・コメント・空行を飛ばして、最初の 1 行', () => {
    expect(firstLineOf('# T\n\n<!-- opt-in -->\n最初の文。\n次')).toBe('最初の文。');
    expect(firstLineOf('')).toBe('');
  });
});

describe('guideGroupOf', () => {
  it('組み込みの上書き（リポジトリ側の同じ id）は組み込みの塊。それ以外は repo', () => {
    expect(guideGroupOf(r('bugs', 'repo'))).toBe('code');
    expect(guideGroupOf(r('security-web'))).toBe('targeted');
    expect(guideGroupOf(r('anything', 'repo'))).toBe('repo');
  });
});

describe('全部の組み込み観点（日本語・英語の本文そのもの）', () => {
  const load = (mods: Record<string, string>, lang: string): { name: string; text: string }[] =>
    Object.entries(mods).map(([path, text]) => ({ name: `${lang}/${path.split('/').pop()}`, text }));
  const files = [
    ...load(import.meta.glob('../../recipes/*.md', { query: '?raw', import: 'default', eager: true }) as Record<string, string>, 'ja'),
    ...load(import.meta.glob('../../recipes/en/*.md', { query: '?raw', import: 'default', eager: true }) as Record<string, string>, 'en'),
  ];

  it('26 観点 × 2 言語が、すべて取り出せる（null が 1 つも無い）', () => {
    expect(files.length).toBe(52);
    expect(files.filter((f) => guideBlocks(f.text) === null).map((f) => f.name)).toEqual([]);
  });

  it('役割の文（「あなたは…」「You are…」）・重大度の基準・出力の規則は、取り出した内容に混ざらない', () => {
    for (const f of files) {
      const text = (guideBlocks(f.text) ?? []).map((b) => b.text).join('\n');
      expect(text, f.name).not.toMatch(/^あなたは(?!、?変更)|^You are a|^You review/m);
      expect(text, f.name).not.toMatch(/`high`|`medium`|`evidence`|`severity`|`detail`/);
    }
  });

  it('先頭の内容が、HTML コメントや見出しの記号ではない（consistency・spec のように、役割の文の前に印がある観点でも）', () => {
    for (const f of files) {
      const first = guideBlocks(f.text)?.[0];
      expect(first?.text, f.name).not.toMatch(/^<!--|^#/);
    }
  });
});

describe('guideBlocks: 印と太字の見出し', () => {
  it('役割の文の前に印のコメントがあっても、役割の文を内容にしない（consistency）', () => {
    const b = guideBlocks('# 題\n\n<!-- related -->\n\nあなたはレビュアーです。\n\n見る観点:\n- A\n\n守ること:\n- r\n');
    expect(b).toEqual([{ kind: 'li', text: 'A', depth: 0 }]);
  });

  it('太字だけの行は小見出しにする（doc-*）', () => {
    const b = guideBlocks('# 題\n役割。\n\n**あなたの守備範囲（これだけを見る）**\n- A\n\n守ること:\n- r\n');
    expect(b).toEqual([
      { kind: 'h', text: 'あなたの守備範囲（これだけを見る）' },
      { kind: 'li', text: 'A', depth: 0 },
    ]);
  });
});

describe('README の表をそのまま出す（README が正）', () => {
  const builtin = Object.keys(import.meta.glob('../../recipes/*.md')).map((p) => p.split('/').pop()!.replace(/\.md$/, ''));
  const recipes = builtin.map((id) => r(id));

  it('parseReadmeSections: 見出し・見出しの下の文・表の行（ID・注記・見るもの）を、書いてある順に取り出す', () => {
    const md = '## 大見出し\n\n### 一つ目（2 観点）\n\n説明の文。\n\n| ID | 見るもの |\n|---|---|\n| `a` | 甲。`code` と **太字** |\n| `b`（実験的） | 乙 |\n\n### 表の無い節\n\n文だけ。\n';
    expect(parseReadmeSections(md)).toEqual([
      {
        heading: '一つ目（2 観点）',
        intro: '説明の文。',
        rows: [
          { id: 'a', suffix: '', text: '甲。`code` と **太字**' },
          { id: 'b', suffix: '（実験的）', text: '乙' },
        ],
      },
    ]);
  });

  for (const [lang, md] of [['ja', readmeJa], ['en', readmeEn]] as const) {
    it(`${lang}: 塊の順・見出し・行の順が、README と同じ。26 観点が過不足なく載る`, () => {
      const model = guideModel(recipes, md);
      expect(model.map((s) => s.key)).toEqual(['code', 'targeted', 'reference', 'tf', 'doc']);
      const readme = parseReadmeSections(md).filter((s) => guideGroupOf({ id: s.rows[0].id } as never) !== 'repo');
      expect(model.map((s) => s.heading)).toEqual(readme.map((s) => s.heading));
      expect(model.map((s) => s.rows.map((x) => x.id))).toEqual(readme.map((s) => s.rows.map((x) => x.id)));
      expect(model.flatMap((s) => s.rows).every((x) => x.fromReadme && x.recipe !== null)).toBe(true); // README に無い観点は 0
      expect(model.flatMap((s) => s.rows).map((x) => x.id).sort()).toEqual([...builtin].sort());
    });
  }

  it('README の文がそのまま「見るもの」になる（本文の箇条書きではない）', () => {
    const model = guideModel(recipes, readmeJa);
    const web = model.flatMap((s) => s.rows).find((x) => x.id === 'security-web')!;
    expect(web.text).toMatch(/^Web アプリ特有の攻撃/);
    expect(model.find((s) => s.key === 'targeted')!.intro).toContain('-r <id>');
  });

  it('README に無い観点（自作・足したばかり）は、その塊の末尾に、本文の最初の 1 行で足す。どの塊でもなければ「このリポジトリの観点」', () => {
    const mine = { ...r('mine', 'repo'), prompt: '# 自作\n\n最初の文。\n- 項目\n' };
    const newer = { ...r('security-new'), prompt: '# 新\n説明の 1 行\n' }; // README にも、組み込みの塊の一覧にも無い id
    const model = guideModel([...recipes, mine, newer], readmeJa);
    const repo = model.find((s) => s.key === 'repo')!;
    expect(repo.heading).toBeNull();
    expect(repo.rows.map((x) => [x.id, x.text, x.fromReadme])).toEqual([
      ['mine', '最初の文。', false],
      ['security-new', '説明の 1 行', false],
    ]);
    expect(model.map((s) => s.key)).toEqual(['code', 'targeted', 'reference', 'tf', 'doc', 'repo']);
  });

  it('README にあって、いまの一覧に無い観点も、README の行は出す（本文の詳細だけ無い）', () => {
    const model = guideModel([r('bugs')], readmeJa);
    const tf = model.find((s) => s.key === 'tf')!;
    expect(tf.rows.length).toBe(5);
    expect(tf.rows.every((x) => x.recipe === null)).toBe(true);
  });
});
