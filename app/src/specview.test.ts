// @vitest-environment jsdom
import { describe, it, expect, vi } from 'vitest';
import { SpecView, MAX_SPEC_CHARS, MAX_SPEC_FILES } from './specview';
import { MESSAGES } from './locales';
import type { SpecFolderListing, SpecParam } from './types';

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

describe('SpecView: 設計書フォルダ（リポジトリの外）', () => {
  const listing = (over: Partial<SpecFolderListing> = {}): SpecFolderListing => ({
    folder: '/docs/MyDocs',
    files: ['design.md', 'sub/req.md', 'sub/tasks.md'],
    skipped: [],
    error: null,
    ...over,
  });
  const q = (view: SpecView, sel: string) => view.root.querySelector(sel) as HTMLElement;
  const qa = (view: SpecView, sel: string) => Array.from(view.root.querySelectorAll(sel)) as HTMLElement[];
  const shown = (el: HTMLElement) => el.style.display !== 'none';
  const makeFolder = (opts: Partial<ConstructorParameters<typeof SpecView>[0]> = {}) => {
    const seen: { params: SpecParam[]; valid: boolean } = { params: [], valid: true };
    const view = new SpecView({ messages, onChange: (params, valid) => { seen.params = params; seen.valid = valid; }, ...opts });
    view.setEnabled(true);
    // チェックボックスの change は、ドキュメントにつながっている要素でだけ出る（jsdom も、仕様どおり）
    document.body.appendChild(view.root);
    return { view, seen };
  };

  it('shows "未設定" and hides the add/clear buttons until a folder is set', () => {
    const { view } = makeFolder();
    expect(q(view, '.spec-folder-label').textContent).toContain(messages.specView.folderNotSet);
    expect(shown(q(view, '.spec-folder-add-btn'))).toBe(false);
    expect(shown(q(view, '.spec-folder-clear-btn'))).toBe(false);
    view.setFolder(listing());
    expect(q(view, '.spec-folder-label').textContent).toContain('/docs/MyDocs');
    expect(shown(q(view, '.spec-folder-add-btn'))).toBe(true);
    expect(shown(q(view, '.spec-folder-clear-btn'))).toBe(true);
    expect(view.currentFolder()).toBe('/docs/MyDocs');
  });

  it('adds several files from the folder at once, marks them, and sends them as source_type folder', async () => {
    const { view, seen } = makeFolder();
    view.setFolder(listing());
    q(view, '.spec-folder-add-btn').click();
    const boxes = qa(view, '.spec-folder-check input') as HTMLInputElement[];
    expect(boxes).toHaveLength(3);
    boxes[0].click();
    boxes[2].click();
    expect(q(view, '.spec-folder-add-selected-btn').textContent).toBe(messages.specView.folderAddSelected(2));
    q(view, '.spec-folder-add-selected-btn').click();
    await flush();
    expect(names(view)).toEqual(['design.md', 'sub/tasks.md']);
    expect(qa(view, '.spec-file-origin').map((e) => e.textContent)).toEqual([messages.specView.folderBadge, messages.specView.folderBadge]);
    expect(seen.params).toEqual([
      { source_type: 'folder', file_path: 'design.md', section: null },
      { source_type: 'folder', file_path: 'sub/tasks.md', section: null },
    ]);
    expect(seen.valid).toBe(true);
    // 追加したものは、次に開いたとき、チェック済みで押せない
    q(view, '.spec-folder-add-btn').click();
    const again = qa(view, '.spec-folder-check input') as HTMLInputElement[];
    expect(again.map((b) => [b.checked, b.disabled])).toEqual([[true, true], [false, false], [true, true]]);
  });

  it('keeps repo files and folder files apart, even with the same relative path, and counts them together against the limit', async () => {
    const { view, seen } = makeFolder();
    view.setFiles(['design.md']);
    view.setFolder(listing());
    await view.addFile('design.md');
    await view.addFile('design.md', 'folder');
    expect(seen.params.map((p) => p.source_type)).toEqual(['file', 'folder']);
    await view.addFile('a.md');
    await view.addFile('b.md');
    await view.addFile('c.md', 'folder');
    expect(seen.params).toHaveLength(MAX_SPEC_FILES);
    await view.addFile('d.md', 'folder');
    expect(seen.params).toHaveLength(MAX_SPEC_FILES);
    expect(q(view, '.spec-file-count').textContent).toBe(messages.specView.maxFilesReached(MAX_SPEC_FILES));
  });

  it('disables the remaining checkboxes when the checked ones would fill the limit', () => {
    const { view } = makeFolder();
    view.setFolder(listing({ files: ['a.md', 'b.md', 'c.md', 'd.md', 'e.md', 'f.md', 'g.md'] }));
    q(view, '.spec-folder-add-btn').click();
    for (let i = 0; i < MAX_SPEC_FILES; i++) (qa(view, '.spec-folder-check input')[i] as HTMLInputElement).click();
    const boxes = qa(view, '.spec-folder-check input') as HTMLInputElement[];
    expect(boxes.filter((b) => b.checked)).toHaveLength(MAX_SPEC_FILES);
    expect(boxes.filter((b) => !b.checked).every((b) => b.disabled)).toBe(true);
  });

  it('uses the folder section loader, not the repo one, for folder files', async () => {
    const repoSel = vi.fn().mockResolvedValue([]);
    const folderSel = vi.fn().mockResolvedValue([{ level: 1, title: '認証', line_start: 1 }]);
    const { view } = makeFolder({ onFileSelect: repoSel, onFolderFileSelect: folderSel });
    view.setFolder(listing());
    await view.addFile('design.md', 'folder');
    await flush();
    expect(folderSel).toHaveBeenCalledWith('design.md');
    expect(repoSel).not.toHaveBeenCalled();
    expect(qa(view, '.spec-section-select option').map((o) => o.textContent)).toContain('認証');
  });

  it('does not drop folder files when the repo file list is refreshed', async () => {
    const { view, seen } = makeFolder();
    view.setFolder(listing());
    await view.addFile('design.md', 'folder');
    await view.addFile('docs/a.md');
    view.setFiles(['other.md']);
    expect(seen.params.map((p) => `${p.source_type}:${p.file_path}`)).toEqual(['folder:design.md']);
  });

  it('drops folder files when the folder changes or is unset, prunes missing ones, and keeps them (with the reason) when the folder cannot be read', async () => {
    const { view, seen } = makeFolder();
    view.setFolder(listing());
    await view.addFile('design.md', 'folder');
    await view.addFile('sub/req.md', 'folder');
    // 同じフォルダで、一覧から消えたものは外れる
    view.setFolder(listing({ files: ['design.md'] }));
    expect(seen.params.map((p) => p.file_path)).toEqual(['design.md']);
    // 読めないとき: 外さず、理由を出し、追加は押せない
    view.setFolder(listing({ files: [], error: 'フォルダを読めません: gone' }));
    expect(seen.params).toHaveLength(1);
    expect(q(view, '.spec-folder-note').textContent).toContain('フォルダを読めません: gone');
    expect((q(view, '.spec-folder-add-btn') as HTMLButtonElement).disabled).toBe(true);
    // 別のフォルダに変えたら、外れる
    view.setFolder(listing({ folder: '/other' }));
    expect(seen.params).toEqual([]);
    // 解除したときも、外れる
    await view.addFile('x.md', 'folder');
    view.setFolder({ folder: null, files: [], skipped: [], error: null });
    expect(seen.params).toEqual([]);
    expect(q(view, '.spec-folder-label').textContent).toContain(messages.specView.folderNotSet);
  });

  it('tells the user which places could not be read and when the folder has no documents', () => {
    const { view } = makeFolder();
    view.setFolder(listing({ skipped: ['locked', 'a/b'] }));
    expect(q(view, '.spec-folder-note').textContent).toContain(messages.specView.folderSkipped(2, 'locked, a/b'));
    view.setFolder(listing({ files: [] }));
    expect(q(view, '.spec-folder-note').textContent).toContain(messages.specView.folderListEmpty);
  });

  it('applies the listing returned by choosing/unsetting the folder, ignores a cancel, and shows a failure', async () => {
    const pick = vi.fn<() => Promise<SpecFolderListing | null>>();
    const clear = vi.fn<() => Promise<SpecFolderListing>>();
    const { view } = makeFolder({ onPickFolder: pick, onClearFolder: clear });
    pick.mockResolvedValueOnce(null);
    q(view, '.spec-folder-pick-btn').click();
    await flush();
    expect(view.currentFolder()).toBeNull();
    pick.mockResolvedValueOnce(listing());
    q(view, '.spec-folder-pick-btn').click();
    await flush();
    expect(view.currentFolder()).toBe('/docs/MyDocs');
    pick.mockRejectedValueOnce('設計書フォルダがフォルダではありません');
    q(view, '.spec-folder-pick-btn').click();
    await flush();
    expect(q(view, '.spec-folder-note').textContent).toContain('設計書フォルダがフォルダではありません');
    expect(view.currentFolder()).toBe('/docs/MyDocs');
    clear.mockResolvedValueOnce({ folder: null, files: [], skipped: [], error: null });
    q(view, '.spec-folder-clear-btn').click();
    await flush();
    expect(view.currentFolder()).toBeNull();
  });

  it('keeps the folder and shows the reason when unsetting fails', async () => {
    const clear = vi.fn<() => Promise<SpecFolderListing>>().mockRejectedValue('設定を書けません');
    const { view } = makeFolder({ onClearFolder: clear });
    view.setFolder(listing());
    await view.addFile('design.md', 'folder');
    q(view, '.spec-folder-clear-btn').click();
    await flush();
    expect(view.currentFolder()).toBe('/docs/MyDocs');
    expect(q(view, '.spec-folder-note').textContent).toContain('設定を書けません');
    expect(names(view)).toEqual(['design.md']);
  });

  it('adds only what fits when the limit was reached after checking, and says so', async () => {
    const { view, seen } = makeFolder();
    view.setFolder(listing({ files: ['a.md', 'b.md', 'c.md'] }));
    await view.addFile('r1.md');
    await view.addFile('r2.md');
    await view.addFile('r3.md');
    q(view, '.spec-folder-add-btn').click();
    const boxes = qa(view, '.spec-folder-check input') as HTMLInputElement[];
    boxes[0].click();
    boxes[1].click();
    // チェックしたあとに、別の設計書が増えて、残り枠が 1 になる
    await view.addFile('r4.md');
    q(view, '.spec-folder-add-selected-btn').click();
    await flush();
    expect(seen.params).toHaveLength(MAX_SPEC_FILES);
    expect(seen.params.filter((p) => p.source_type === 'folder').map((p) => p.file_path)).toEqual(['a.md']);
    expect(q(view, '.spec-folder-note').textContent).toContain(messages.specView.folderAddTruncated(1, 2, MAX_SPEC_FILES));
  });

  it('tells the user when the headings of a folder file could not be read, and keeps the file', async () => {
    const { view, seen } = makeFolder({ onFolderFileSelect: vi.fn().mockRejectedValue('読めません') });
    view.setFolder(listing());
    await view.addFile('design.md', 'folder');
    await flush();
    expect(seen.params.map((p) => p.file_path)).toEqual(['design.md']);
    expect(q(view, '.spec-folder-note').textContent).toContain(messages.specView.folderSectionsFailed('design.md', '読めません'));
  });

  it('ignores the sections of a file that was removed (folder unset) while they were loading', async () => {
    let release: (v: never[]) => void = () => {};
    const slow = new Promise<never[]>((r) => { release = r; });
    const { view, seen } = makeFolder({ onFolderFileSelect: () => slow });
    view.setFolder(listing());
    const adding = view.addFile('design.md', 'folder');
    view.setFolder({ folder: null, files: [], skipped: [], error: null });
    release([]);
    await adding;
    expect(seen.params).toEqual([]);
    expect(names(view)).toEqual([]);
  });

  it('follows a language switch for the folder row', () => {
    const { view } = makeFolder();
    view.setFolder(listing());
    view.setMessages(MESSAGES.en);
    expect(q(view, '.spec-folder-label').textContent).toContain(MESSAGES.en.specView.folderLabel);
    expect(q(view, '.spec-folder-pick-btn').textContent).toBe(MESSAGES.en.specView.folderPick);
    expect(q(view, '.spec-folder-clear-btn').textContent).toBe(MESSAGES.en.specView.folderClear);
  });
});
