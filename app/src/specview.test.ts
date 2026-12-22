// @vitest-environment jsdom
import { describe, it, expect, vi } from 'vitest';
import { SpecView, MAX_SPEC_CHARS, MAX_SPEC_FILES } from './specview';
import { MESSAGES } from './locales';
import type { SpecFolderInfo, SpecFolderList, SpecParam } from './types';

const messages = MESSAGES.ja;
const flush = () => new Promise((r) => setTimeout(r, 0));

/** 変更の通知を溜めておく部品付きで作る */
function make(opts: { onFileSelect?: (p: string) => Promise<any> } = {}) {
  const seen: { params: SpecParam[]; valid: boolean } = { params: [], valid: true };
  const view = new SpecView({
    messages,
    onFileSelect: opts.onFileSelect,
    onChange: (params, valid) => {
      seen.params = params;
      seen.valid = valid;
    },
  });
  return { view, seen };
}

const names = (view: SpecView) => Array.from(view.root.querySelectorAll('.spec-file-item-name')).map((e) => e.textContent);

describe('SpecView', () => {
  it('initializes as disabled and hidden', () => {
    const view = new SpecView({ messages });
    expect(view.isEnabled()).toBe(false);
    expect(view.getParams()).toEqual([]);
    expect(view.isValid()).toBe(true);
    const container = view.root.querySelector('.spec-container') as HTMLElement;
    expect(container.style.display).toBe('none');
  });

  it('enabling changes visibility and valid state', () => {
    const { view, seen } = make();
    view.setEnabled(true);
    expect(view.isEnabled()).toBe(true);
    // 初期状態ではファイルが未選択なので invalid
    expect(seen.valid).toBe(false);
    expect(seen.params).toEqual([]);
    const container = view.root.querySelector('.spec-container') as HTMLElement;
    expect(container.style.display).toBe('');
  });

  it('adds a file, fetches its sections and lets you pick a section per file', async () => {
    const onFileSelect = vi.fn().mockResolvedValue([
      { level: 1, title: '仕様書', line_start: 1 },
      { level: 2, title: '認証節', line_start: 5 },
    ]);
    const { view, seen } = make({ onFileSelect });
    view.setEnabled(true);
    view.setFiles(['docs/auth.md', 'README.md']);

    await view.addFile('docs/auth.md');
    await flush();

    expect(onFileSelect).toHaveBeenCalledWith('docs/auth.md');
    expect(view.isValid()).toBe(true);
    expect(seen.params).toEqual([{ source_type: 'file', file_path: 'docs/auth.md', section: null }]);

    const sectionSelect = view.root.querySelector('.spec-section-select') as HTMLSelectElement;
    expect(sectionSelect.disabled).toBe(false);
    sectionSelect.value = '認証節';
    sectionSelect.dispatchEvent(new Event('change'));
    expect(seen.params).toEqual([{ source_type: 'file', file_path: 'docs/auth.md', section: '認証節' }]);
  });

  it('keeps several files in the order they were added, each with its own section', async () => {
    const onFileSelect = vi.fn(async (p: string) => (p === 'docs/design.md' ? [{ level: 2, title: '認証', line_start: 3 }] : []));
    const { view, seen } = make({ onFileSelect });
    view.setEnabled(true);
    view.setFiles(['docs/req.md', 'docs/design.md', 'docs/tasks.md']);

    await view.addFile('docs/design.md');
    await view.addFile('docs/req.md');
    await view.addFile('docs/tasks.md');
    await flush();

    expect(names(view)).toEqual(['docs/design.md', 'docs/req.md', 'docs/tasks.md']);
    // 節の選択肢が出るのは、節のあるファイルだけ。節は、そのファイルにだけ効く
    const selects = view.root.querySelectorAll('.spec-section-select');
    expect(selects.length).toBe(1);
    (selects[0] as HTMLSelectElement).value = '認証';
    selects[0].dispatchEvent(new Event('change'));
    expect(seen.params).toEqual([
      { source_type: 'file', file_path: 'docs/design.md', section: '認証' },
      { source_type: 'file', file_path: 'docs/req.md', section: null },
      { source_type: 'file', file_path: 'docs/tasks.md', section: null },
    ]);
    expect((view.root.querySelector('.spec-file-count') as HTMLElement).textContent).toBe('3 / 5 件を指定中');
  });

  it('ignores a duplicate or empty path and stops at the file limit with a notice', async () => {
    const { view, seen } = make();
    view.setEnabled(true);
    await view.addFile('docs/a.md');
    await view.addFile(' docs/a.md ');
    await view.addFile('   ');
    expect(names(view)).toEqual(['docs/a.md']);

    for (let i = 1; i < MAX_SPEC_FILES; i++) await view.addFile(`docs/f${i}.md`);
    expect(names(view).length).toBe(MAX_SPEC_FILES);
    expect(seen.valid).toBe(true);

    await view.addFile('docs/over.md');
    expect(names(view).length).toBe(MAX_SPEC_FILES);
    expect(names(view)).not.toContain('docs/over.md');
    const count = view.root.querySelector('.spec-file-count') as HTMLElement;
    expect(count.textContent).toContain('最大 5 件');
    expect(count.className).toContain('over-limit');

    // 1 件外すと、また足せて、知らせも消える
    view.removeFile(0);
    expect(count.className).not.toContain('over-limit');
    await view.addFile('docs/over.md');
    expect(names(view)).toContain('docs/over.md');
  });

  it('removes one file (button) and clears all', async () => {
    const { view, seen } = make();
    view.setEnabled(true);
    await view.addFile('docs/a.md');
    await view.addFile('docs/b.md');
    (view.root.querySelectorAll('.spec-file-remove-btn')[0] as HTMLButtonElement).click();
    expect(names(view)).toEqual(['docs/b.md']);
    expect(seen.params.map((p) => p.file_path)).toEqual(['docs/b.md']);

    view.clearFile();
    expect(names(view)).toEqual([]);
    expect(seen.params).toEqual([]);
    expect(seen.valid).toBe(false);
  });

  it('adds a file when a path is typed and confirmed, and empties the input', async () => {
    const { view, seen } = make();
    view.setEnabled(true);
    const input = view.root.querySelector('.spec-file-path-display') as HTMLInputElement;
    input.value = 'docs/typed.md';
    input.dispatchEvent(new Event('change'));
    await flush();
    expect(input.value).toBe('');
    expect(seen.params.map((p) => p.file_path)).toEqual(['docs/typed.md']);
  });

  it('drops files that are not candidates of the repository when the candidates change', async () => {
    const { view } = make();
    view.setEnabled(true);
    view.setFiles(['docs/a.md', 'docs/b.md']);
    await view.addFile('docs/a.md');
    await view.addFile('docs/b.md');
    view.setFiles(['docs/b.md', 'docs/c.md']); // 別のリポジトリに切り替わった
    expect(names(view)).toEqual(['docs/b.md']);
    view.setFiles([]);
    expect(names(view)).toEqual([]);
  });

  it('disables every control, including the per-file ones', async () => {
    const { view } = make({ onFileSelect: async () => [{ level: 1, title: 'x', line_start: 1 }] });
    view.setEnabled(true);
    await view.addFile('docs/a.md');
    await flush();
    view.setDisabled(true);
    expect((view.root.querySelector('.spec-file-btn') as HTMLButtonElement).disabled).toBe(true);
    expect((view.root.querySelector('.spec-file-remove-btn') as HTMLButtonElement).disabled).toBe(true);
    expect((view.root.querySelector('.spec-section-select') as HTMLSelectElement).disabled).toBe(true);
    view.setDisabled(false);
    expect((view.root.querySelector('.spec-file-remove-btn') as HTMLButtonElement).disabled).toBe(false);
  });

  it('paste mode uses only the pasted text (one document) and keeps the file list for later', async () => {
    const { view, seen } = make();
    view.setEnabled(true);
    await view.addFile('docs/a.md');
    view.setMode('paste');
    expect(seen.valid).toBe(false); // 貼り付けが空
    expect(seen.params).toEqual([]);

    const textarea = view.root.querySelector('.spec-textarea') as HTMLTextAreaElement;
    textarea.value = '要件仕様テキスト';
    textarea.dispatchEvent(new Event('input'));
    expect(seen.valid).toBe(true);
    expect(seen.params).toEqual([{ source_type: 'paste', paste_text: '要件仕様テキスト' }]);

    view.setMode('file');
    expect(seen.params.map((p) => p.file_path)).toEqual(['docs/a.md']);
  });

  it('paste mode validates length and enforces upper limit', () => {
    const { view, seen } = make();
    view.setEnabled(true);
    view.setMode('paste');

    const textarea = view.root.querySelector('.spec-textarea') as HTMLTextAreaElement;
    const counter = view.root.querySelector('.spec-char-counter') as HTMLElement;

    // 空の入力
    expect(seen.valid).toBe(false);
    expect(seen.params).toEqual([]);

    // 正常なテキスト入力
    textarea.value = '要件仕様テキスト';
    textarea.dispatchEvent(new Event('input'));
    expect(seen.valid).toBe(true);
    expect(seen.params).toEqual([{ source_type: 'paste', paste_text: '要件仕様テキスト' }]);
    expect(counter.textContent).toContain('8 文字');

    // 上限超過
    textarea.value = 'a'.repeat(MAX_SPEC_CHARS + 1);
    textarea.dispatchEvent(new Event('input'));
    expect(seen.valid).toBe(false);
    expect(counter.className).toContain('over-limit');
    expect(counter.textContent).toContain('上限超過');
  });

  it('clear button resets textarea and validity', () => {
    const view = new SpecView({ messages });
    view.setEnabled(true);
    view.setMode('paste');

    const textarea = view.root.querySelector('.spec-textarea') as HTMLTextAreaElement;
    textarea.value = 'メモ';
    textarea.dispatchEvent(new Event('input'));
    expect(view.isValid()).toBe(true);

    const clearBtn = view.root.querySelector('.spec-paste-panel .spec-clear-btn') as HTMLButtonElement;
    clearBtn.click();

    expect(textarea.value).toBe('');
    expect(view.isValid()).toBe(false);
  });

  it('shows the English texts when the language changes', async () => {
    const { view } = make();
    view.setEnabled(true);
    await view.addFile('docs/a.md');
    view.setMessages(MESSAGES.en);
    expect((view.root.querySelector('.spec-file-count') as HTMLElement).textContent).toBe('1 / 5 files selected');
    expect((view.root.querySelector('.spec-file-remove-btn') as HTMLButtonElement).textContent).toBe('Remove');
  });
});

describe('SpecView: リポジトリ内のファイルを、ダイアログで複数選ぶ', () => {
  it('adds all the chosen files at once, skips duplicates, and adds only what fits with a notice', async () => {
    const seen: { params: SpecParam[] } = { params: [] };
    const view = new SpecView({ messages, onChange: (p) => { seen.params = p; }, onPickFile: async () => ['a.md', 'b.md', 'a.md', 'c.md', 'd.md', 'e.md', 'f.md'] });
    view.setEnabled(true);
    document.body.appendChild(view.root);
    (view.root.querySelector('.spec-file-btn') as HTMLButtonElement).click();
    await flush();
    expect(seen.params.map((p) => p.file_path)).toEqual(['a.md', 'b.md', 'c.md', 'd.md', 'e.md']);
    expect(view.root.querySelector('.spec-folder-note')!.textContent).toContain(messages.specView.folderAddTruncated(5, 6, MAX_SPEC_FILES));
  });

  it('does nothing when the dialog is cancelled', async () => {
    const seen: { params: SpecParam[] } = { params: [] };
    const view = new SpecView({ messages, onChange: (p) => { seen.params = p; }, onPickFile: async () => null });
    view.setEnabled(true);
    document.body.appendChild(view.root);
    (view.root.querySelector('.spec-file-btn') as HTMLButtonElement).click();
    await flush();
    expect(seen.params).toEqual([]);
  });
});

describe('SpecView: 設計書フォルダ（リポジトリの外。全体で最大 3 個）', () => {
  const D = '/docs/MyDocs';
  const info = (over: Partial<SpecFolderInfo> = {}): SpecFolderInfo => ({ folder: D, error: null, ...over });
  const list = (...folders: SpecFolderInfo[]): SpecFolderList => ({ folders, error: null });
  const q = (view: SpecView, sel: string) => view.root.querySelector(sel) as HTMLElement;
  const qa = (view: SpecView, sel: string) => Array.from(view.root.querySelectorAll(sel)) as HTMLElement[];
  const makeFolder = (opts: Partial<ConstructorParameters<typeof SpecView>[0]> = {}) => {
    const seen: { params: SpecParam[]; valid: boolean } = { params: [], valid: true };
    const view = new SpecView({ messages, onChange: (params, valid) => { seen.params = params; seen.valid = valid; }, ...opts });
    view.setEnabled(true);
    document.body.appendChild(view.root);
    return { view, seen };
  };
  const adds = (view: SpecView) => qa(view, '.spec-folder-add-btn') as HTMLButtonElement[];

  it('shows a hint to register folders in the settings and no add button until one is registered', () => {
    const pick = vi.fn();
    const { view } = makeFolder({ onPickFolderFiles: pick });
    expect(adds(view)).toHaveLength(0);
    expect(q(view, '.spec-folder-note').textContent).toContain(messages.specView.folderNotSetHint);
    view.setFolders(list(info()));
    expect(adds(view)).toHaveLength(1);
    expect(adds(view)[0].textContent).toBe(messages.specView.folderAdd('MyDocs'));
    expect(adds(view)[0].disabled).toBe(false);
    expect(q(view, '.spec-folder-note').textContent).not.toContain(messages.specView.folderNotSetHint);
    expect(pick).not.toHaveBeenCalled();
    // 登録・解除のボタンは、ここには無い（設定の「リポジトリ」）
    expect(qa(view, '.spec-folder-pick-btn, .spec-folder-clear-btn')).toHaveLength(0);
  });

  it('has one add button per registered folder and opens the dialog at that folder', async () => {
    const pick = vi.fn<(f: string) => Promise<string[] | null>>().mockResolvedValue(null);
    const { view } = makeFolder({ onPickFolderFiles: pick });
    view.setFolders(list(info(), info({ folder: '/other/Specs/' }), info({ folder: '/third' })));
    expect(adds(view).map((b) => b.textContent)).toEqual(['MyDocs', 'Specs', 'third'].map((n) => messages.specView.folderAdd(n)));
    adds(view)[1].click();
    await flush();
    expect(pick).toHaveBeenCalledWith('/other/Specs/');
  });

  it('adds the files chosen in the dialog at once, labels them by folder name, and sends the absolute paths as source_type folder', async () => {
    const { view, seen } = makeFolder({ onPickFolderFiles: async () => [`${D}/design.md`, `${D}/sub/tasks.md`, `${D}/design.md`] });
    view.setFolders(list(info()));
    adds(view)[0].click();
    await flush();
    expect(names(view)).toEqual(['MyDocs/design.md', 'MyDocs/sub/tasks.md']);
    expect(qa(view, '.spec-file-origin').map((e) => e.textContent)).toEqual([messages.specView.folderBadge, messages.specView.folderBadge]);
    expect(seen.params).toEqual([
      { source_type: 'folder', file_path: `${D}/design.md`, section: null },
      { source_type: 'folder', file_path: `${D}/sub/tasks.md`, section: null },
    ]);
    // すでに指定したものを、もう一度選んでも、増えない
    adds(view)[0].click();
    await flush();
    expect(names(view)).toEqual(['MyDocs/design.md', 'MyDocs/sub/tasks.md']);
  });

  it('adds a file of a registered folder as a folder document even when it comes from "choose file"', async () => {
    const { view, seen } = makeFolder({ onPickFile: async () => [`${D}/design.md`, 'docs/a.md', `${D}-other/x.md`] });
    view.setFolders(list(info()));
    (view.root.querySelector('.spec-file-btn') as HTMLButtonElement).click();
    await flush();
    expect(seen.params).toEqual([
      { source_type: 'folder', file_path: `${D}/design.md`, section: null },
      { source_type: 'file', file_path: 'docs/a.md', section: null },
      { source_type: 'file', file_path: `${D}-other/x.md`, section: null },
    ]);
  });

  it('judges and labels pasted text with the limit it is given, both raised and lowered', () => {
    const { view, seen } = make();
    view.setEnabled(true);
    view.setMode('paste');
    const textarea = view.root.querySelector('.spec-textarea') as HTMLTextAreaElement;
    const counter = view.root.querySelector('.spec-char-counter') as HTMLElement;
    textarea.value = 'a'.repeat(35_000);
    textarea.dispatchEvent(new Event('input'));
    expect(seen.valid).toBe(false);
    view.setMaxChars(40_000);
    expect(seen.valid).toBe(true);
    expect(counter.className).not.toContain('over-limit');
    view.setMaxChars(1_000);
    expect(seen.valid).toBe(false);
    expect(counter.textContent).toContain('1,000');
  });

  it('does nothing when the dialog is cancelled, and shows the reason when it fails', async () => {
    const pick = vi.fn<(f: string) => Promise<string[] | null>>().mockResolvedValueOnce(null).mockRejectedValueOnce('登録した設計書フォルダの、どれの中にもないファイルです: /x.md');
    const { view, seen } = makeFolder({ onPickFolderFiles: pick });
    view.setFolders(list(info()));
    adds(view)[0].click();
    await flush();
    expect(seen.params).toEqual([]);
    adds(view)[0].click();
    await flush();
    expect(seen.params).toEqual([]);
    expect(q(view, '.spec-folder-note').textContent).toContain('どれの中にもない');
  });

  it('keeps repo files and folder files apart, even with the same file name, and counts them together against the limit', async () => {
    const { view, seen } = makeFolder();
    view.setFiles(['design.md']);
    view.setFolders(list(info()));
    await view.addFile('design.md');
    await view.addFile(`${D}/design.md`, 'folder');
    expect(seen.params.map((p) => p.source_type)).toEqual(['file', 'folder']);
    await view.addFile('a.md');
    await view.addFile('b.md');
    await view.addFile(`${D}/c.md`, 'folder');
    expect(seen.params).toHaveLength(MAX_SPEC_FILES);
    await view.addFile(`${D}/d.md`, 'folder');
    expect(seen.params).toHaveLength(MAX_SPEC_FILES);
    expect(q(view, '.spec-file-count').textContent).toBe(messages.specView.maxFilesReached(MAX_SPEC_FILES));
  });

  it('adds only what fits when the limit is reached while choosing, and says so', async () => {
    const { view, seen } = makeFolder({ onPickFolderFiles: async () => [`${D}/a.md`, `${D}/b.md`, `${D}/c.md`] });
    view.setFolders(list(info()));
    for (const f of ['r1.md', 'r2.md', 'r3.md', 'r4.md']) await view.addFile(f);
    adds(view)[0].click();
    await flush();
    expect(seen.params).toHaveLength(MAX_SPEC_FILES);
    expect(seen.params.filter((p) => p.source_type === 'folder').map((p) => p.file_path)).toEqual([`${D}/a.md`]);
    expect(q(view, '.spec-folder-note').textContent).toContain(messages.specView.folderAddTruncated(1, 3, MAX_SPEC_FILES));
  });

  it('uses the folder section loader, not the repo one, for folder files', async () => {
    const repoSel = vi.fn().mockResolvedValue([]);
    const folderSel = vi.fn().mockResolvedValue([{ level: 1, title: '認証', line_start: 1 }]);
    const { view } = makeFolder({ onFileSelect: repoSel, onFolderFileSelect: folderSel });
    view.setFolders(list(info()));
    await view.addFile(`${D}/design.md`, 'folder');
    await flush();
    expect(folderSel).toHaveBeenCalledWith(`${D}/design.md`);
    expect(repoSel).not.toHaveBeenCalled();
    expect(qa(view, '.spec-section-select option').map((o) => o.textContent)).toContain('認証');
  });

  it('does not drop folder files when the repo file list is refreshed', async () => {
    const { view, seen } = makeFolder();
    view.setFolders(list(info()));
    await view.addFile(`${D}/design.md`, 'folder');
    await view.addFile('docs/a.md');
    view.setFiles(['other.md']);
    expect(seen.params.map((p) => `${p.source_type}:${p.file_path}`)).toEqual([`folder:${D}/design.md`]);
  });

  it('drops only the files of a folder that is no longer registered, and keeps everything (with the reason) when the list cannot be read', async () => {
    const { view, seen } = makeFolder({ onPickFolderFiles: vi.fn() });
    const two = list(info(), info({ folder: '/other' }));
    view.setFolders(two);
    await view.addFile(`${D}/design.md`, 'folder');
    await view.addFile('/other/x.md', 'folder');
    // 一覧を読めないとき: 外さず、理由を出す
    view.setFolders({ folders: [], error: '設計書フォルダの設定が正しくありません' });
    expect(seen.params).toHaveLength(2);
    expect(q(view, '.spec-folder-note').textContent).toContain('正しくありません');
    // フォルダが読めないとき: 外さず、理由を出し、そのフォルダの追加は押せない
    view.setFolders(list(info({ error: '設計書フォルダを読めません: gone' }), info({ folder: '/other' })));
    expect(seen.params).toHaveLength(2);
    expect(q(view, '.spec-folder-note').textContent).toContain('設計書フォルダを読めません: gone');
    expect(adds(view).map((b) => b.disabled)).toEqual([true, false]);
    // 片方の登録を外したら、そのフォルダの設計書だけ外れる
    view.setFolders(list(info()));
    expect(seen.params.map((p) => p.file_path)).toEqual([`${D}/design.md`]);
    // 全部外したときも、外れる
    view.setFolders(list());
    expect(seen.params).toEqual([]);
    expect(adds(view)).toHaveLength(0);
  });

  it('labels a document by the folder name even when the registered folder ends with a slash', async () => {
    const { view } = makeFolder();
    view.setFolders(list(info({ folder: '/other/Specs/' })));
    await view.addFile('/other/Specs/a.md', 'folder');
    await view.addFile('/other/Specs/sub/b.md', 'folder');
    expect(names(view)).toEqual(['Specs/a.md', 'Specs/sub/b.md']);
  });

  it('keeps the documents of a folder with backslash separators (Windows paths) after the list is refreshed', async () => {
    const { view, seen } = makeFolder();
    const win = info({ folder: 'C:\\Docs\\Specs' });
    view.setFolders(list(win));
    await view.addFile('C:\\Docs\\Specs\\a.md', 'folder');
    view.setFolders(list(win));
    expect(seen.params.map((p) => p.file_path)).toEqual(['C:\\Docs\\Specs\\a.md']);
    expect(names(view)).toEqual(['Specs\\a.md']);
    expect(adds(view)[0].textContent).toBe(messages.specView.folderAdd('Specs'));
    // 名前が前方一致するだけの別のフォルダは、中ではない
    await view.addFile('C:\\Docs\\Specs-secret\\x.md', 'folder');
    view.setFolders(list(win));
    expect(seen.params.map((p) => p.file_path)).toEqual(['C:\\Docs\\Specs\\a.md']);
  });

  it('does not notify a change when the registered folders change but the specified documents do not', () => {
    const onChange = vi.fn();
    const { view } = makeFolder({ onChange });
    onChange.mockClear();
    view.setFolders(list(info()));
    view.setFolders(list(info(), info({ folder: '/other' })));
    expect(onChange).not.toHaveBeenCalled();
  });

  it('does not treat a folder whose name only starts the same as the registered one as inside it', async () => {
    const { view, seen } = makeFolder();
    view.setFolders(list(info()));
    await view.addFile(`${D}-secret/x.md`, 'folder');
    view.setFolders(list(info()));
    expect(seen.params).toEqual([]);
  });

  it('tells the user when the headings of a folder file could not be read, and keeps the file', async () => {
    const { view, seen } = makeFolder({ onFolderFileSelect: vi.fn().mockRejectedValue('読めません') });
    view.setFolders(list(info()));
    await view.addFile(`${D}/design.md`, 'folder');
    await flush();
    expect(seen.params.map((p) => p.file_path)).toEqual([`${D}/design.md`]);
    expect(q(view, '.spec-folder-note').textContent).toContain(messages.specView.folderSectionsFailed(`${D}/design.md`, '読めません'));
  });

  it('ignores the sections of a file that was removed (folder unregistered) while they were loading', async () => {
    let release: (v: never[]) => void = () => {};
    const slow = new Promise<never[]>((r) => { release = r; });
    const { view, seen } = makeFolder({ onFolderFileSelect: () => slow });
    view.setFolders(list(info()));
    const adding = view.addFile(`${D}/design.md`, 'folder');
    view.setFolders(list());
    release([]);
    await adding;
    expect(seen.params).toEqual([]);
    expect(names(view)).toEqual([]);
  });

  it('follows a language switch for the folder row', () => {
    const { view } = makeFolder();
    view.setFolders(list(info()));
    view.setMessages(MESSAGES.en);
    expect(q(view, '.spec-folder-label').textContent).toContain(MESSAGES.en.specView.folderLabel);
    expect(adds(view)[0].textContent).toBe(MESSAGES.en.specView.folderAdd('MyDocs'));
  });
});
