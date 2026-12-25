import { describe, expect, it } from 'vitest';
import { DOC_IDS, initialCheckedIds, isSelectOnly, recipesForDiff, TARGETED_SECURITY_IDS } from './recipescope';
import type { Recipe } from './types';

const r = (id: string, kind: 'llm' | 'tool' = 'llm'): Recipe => ({ id, title: id, source: 'builtin', prompt: '', kind });
const CODE = ['bugs', 'errors', 'security', 'performance', 'tests', 'consistency'];
const TF = ['tf-state', 'tf-replace', 'tf-repro', 'tf-security', 'tf-refs'];
const DOC = ['doc-core', 'doc-claims', 'doc-reality', 'doc-steps', 'builder-check'];
const all = [...CODE, ...TF, ...DOC].map((id) => r(id)).concat(r('lint', 'tool'), r('mine'));
const ids = (files: string[]): string[] => recipesForDiff(all, files.map((path) => ({ path }))).map((x) => x.id);

describe('recipesForDiff', () => {
  it('コードだけの差分では、Terraform を出さず、ほかは全部出す', () => {
    expect(ids(['src/a.ts', 'README.md'])).toEqual([...CODE, ...DOC, 'lint', 'mine']);
  });

  it('Terraform だけの差分では、コードの観点を隠し、Terraform の 5 つとリンターだけ出す', () => {
    expect(ids(['infra/main.tf', 'infra/prod.tfvars', '.terraform.lock.hcl'])).toEqual([...TF, 'lint', 'mine']);
  });

  it('文書・設定が混ざっても、数えるファイルが Terraform だけなら、Terraform だけにする', () => {
    expect(ids(['infra/main.tf', 'README.md', '.github/workflows/plan.yml', 'Makefile'])).toEqual([...TF, ...DOC, 'lint', 'mine']);
  });

  it('文書・設定だけの差分は、コードの扱い（Terraform を出さない）に、文書の観点を足す', () => {
    expect(ids(['README.md', 'config.yml'])).toEqual([...CODE, ...DOC, 'lint', 'mine']);
  });

  it('コードと Terraform が混ざる差分では、全部出す', () => {
    expect(ids(['src/a.ts', 'infra/main.tf', 'docs/a.md'])).toHaveLength(all.length);
  });

  it('差分が空のときは、何に向くか判断できないので、全部の観点を出す', () => {
    expect(ids([])).toEqual(all.map((x) => x.id));
    for (const t of [...TF, ...DOC]) expect(ids([])).toContain(t);
  });

  it('拡張子は大文字小文字を区別せず、ディレクトリ名の . は拡張子にしない', () => {
    expect(ids(['MAIN.TF'])).toContain('tf-state');
    expect(ids(['modules.tf/readme'])).not.toContain('tf-state');
  });

  it('自分で足した観点とリンターは、いつも出す', () => {
    expect(ids(['a.tf'])).toEqual(expect.arrayContaining(['lint', 'mine']));
  });

  it('文書の観点は、文書（md・mdx・txt・rst）が差分にあるときだけ出し、コードの観点は隠さない', () => {
    for (const f of ['README.md', 'a/b.MDX', 'notes.txt', 'doc/index.rst']) {
      expect(ids([f])).toEqual(expect.arrayContaining(DOC));
      expect(ids([f])).toEqual(expect.arrayContaining(CODE));
    }
    for (const d of DOC) expect(ids(['src/a.ts'])).not.toContain(d);
    for (const d of DOC) expect(ids(['config.yml', 'package.json'])).not.toContain(d);
  });

  it('DOC_IDS には文書観点 4 つが含まれる', () => {
    expect(DOC_IDS).toEqual(['doc-core', 'doc-claims', 'doc-reality', 'doc-steps', 'builder-check']);
  });
});

describe('initialCheckedIds（初めて起動したときに、チェックしておく観点）', () => {
  it('観点 conventions 以外は、すべてチェックする（これまでの動作）。conventions は、利用者が選ぶまで、チェックしない', () => {
    const list = [...all, r('conventions')];
    const got = initialCheckedIds(list);
    expect(got).toContain('bugs');
    expect(got).toContain('mine');
    expect(got).toContain('lint');
    expect(got).not.toContain('conventions');
    expect(got.length).toBe(list.length - 1);
  });
});

describe('観点 refactor', () => {
  it('コードの観点と同じく、Terraform だけの差分では隠し、コードの差分では出す', () => {
    const list = [r('refactor'), ...TF.map((id) => r(id))];
    const got = (files: string[]): string[] => recipesForDiff(list, files.map((path) => ({ path }))).map((x) => x.id);
    expect(got(['infra/main.tf'])).toEqual(TF);
    expect(got(['src/a.ts'])).toEqual(['refactor']);
  });
});

describe('対象を絞ったセキュリティ（opt-in）', () => {
  const opt = (id: string): Recipe => ({ ...r(id), opt_in: true });
  const targeted = TARGETED_SECURITY_IDS.map(opt);

  it('並びは、当てはまる範囲が広い順（Web → パスワード認証 → OAuth → LLM → デスクトップ）', () => {
    expect(TARGETED_SECURITY_IDS).toEqual(['security-web', 'security-auth', 'security-oauth', 'security-llm', 'security-desktop']);
  });

  it('初回のチェックにも「すべて選ぶ」にも含めない（conventions と同じ。CLI の --all と揃える）', () => {
    const list = [r('bugs'), r('security'), ...targeted, r('conventions')];
    expect(initialCheckedIds(list)).toEqual(['bugs', 'security']);
    expect(list.filter((x) => !isSelectOnly(x)).map((x) => x.id)).toEqual(['bugs', 'security']);
  });

  it('リポジトリ側の opt-in の観点も、印があれば同じに外す', () => {
    const mine: Recipe = { ...r('mine'), source: 'repo', opt_in: true };
    expect(initialCheckedIds([r('bugs'), mine])).toEqual(['bugs']);
  });

  it('Terraform だけの差分では、コードの観点と同じく隠す。コードの差分では出す', () => {
    const list = [...CODE.map((id) => r(id)), ...TF.map((id) => r(id)), ...targeted];
    const got = (files: string[]): string[] => recipesForDiff(list, files.map((path) => ({ path }))).map((x) => x.id);
    expect(got(['infra/main.tf'])).toEqual(TF);
    expect(got(['src/a.ts'])).toEqual([...CODE, ...TARGETED_SECURITY_IDS]);
  });
});
