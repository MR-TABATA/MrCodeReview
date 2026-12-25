import type { Messages } from './locales';
import type { SectionMeta, SpecFolderInfo, SpecFolderList, SpecParam } from './types';

/** 貼り付けた文書、または 1 つのファイル（の節）の文字数の上限。合計の上限は、実行のときにバックエンドが確かめる */
export const MAX_SPEC_CHARS = 30_000;
/** ファイルで指定できる設計書の件数の上限（バックエンドの `MAX_SPEC_FILES` と同じ） */
export const MAX_SPEC_FILES = 5;

export interface SpecViewOptions {
  messages: Messages;
  onChange?: (params: SpecParam[], valid: boolean) => void;
  onFileSelect?: (filePath: string) => Promise<SectionMeta[]>;
  /** リポジトリ内の設計書を、ファイル選択のダイアログで（複数）選ぶ。やめたら null */
  onPickFile?: () => Promise<string[] | null>;
  /** 登録した設計書フォルダ（設定の「リポジトリ」で登録。全体で最大 3 個）を開いたダイアログで、設計書を（複数）選ぶ。絶対パスを返す。やめたら null */
  onPickFolderFiles?: (folder: string) => Promise<string[] | null>;
  /** 設計書フォルダの中の 1 ファイル（絶対パス）の、見出し（節）の一覧 */
  onFolderFileSelect?: (filePath: string) => Promise<SectionMeta[]>;
}

/** どこの設計書か: リポジトリの中（file）か、設計書フォルダ（リポジトリの外。folder）か */
type SpecOrigin = 'file' | 'folder';

/** 指定した設計書ファイル 1 件。節は、ファイルごとに選ぶ */
interface SpecItem {
  origin: SpecOrigin;
  path: string;
  section: string;
  sections: SectionMeta[];
}

/** パスの末尾の区切り（`/`・`\`）を取る（Windows のパスも扱う） */
function trimTrailingSeparators(p: string): string {
  return p.replace(/[\\/]+$/, '');
}

/** フォルダの名前（最後の要素）。取れないとき（`/` だけ）は、パスそのまま */
function baseName(p: string): string {
  return trimTrailingSeparators(p).split(/[\\/]/).pop() || p;
}

/** `path` が、フォルダ `folder` の中か。区切りは `/` と `\` の両方。名前が前方一致するだけの別のフォルダ（`MyDocs-secret`）は、中ではない */
function insideFolder(folder: string, path: string): boolean {
  const root = trimTrailingSeparators(folder);
  return path.length > root.length && path.startsWith(root) && (path[root.length] === '/' || path[root.length] === '\\');
}

export class SpecView {
  public readonly root: HTMLElement;
  private messages: Messages;
  private readonly onChange?: (params: SpecParam[], valid: boolean) => void;
  private readonly onFileSelect?: (filePath: string) => Promise<SectionMeta[]>;
  private readonly onPickFile?: () => Promise<string[] | null>;
  private readonly onPickFolderFiles?: (folder: string) => Promise<string[] | null>;
  private readonly onFolderFileSelect?: (filePath: string) => Promise<SectionMeta[]>;

  private enabled: boolean = false;
  private disabled: boolean = false;
  private mode: 'file' | 'paste' = 'file';
  private files: string[] = [];
  private items: SpecItem[] = [];
  private pasteText: string = '';
  private maxChars = MAX_SPEC_CHARS;
  private folders: SpecFolderInfo[] = [];
  /** 登録の一覧を読めなかった理由（読めたら null） */
  private foldersError: string | null = null;
  /** 設計書フォルダの操作の失敗（選べない・解除できない）。次の操作か、一覧の更新で消す */
  private folderMessage: string = '';

  private readonly toggleCheckbox: HTMLInputElement;
  private readonly cardTitle: HTMLElement;
  private readonly container: HTMLElement;
  private readonly tabFileBtn: HTMLButtonElement;
  private readonly tabPasteBtn: HTMLButtonElement;
  private readonly filePanel: HTMLElement;
  private readonly pastePanel: HTMLElement;
  private readonly pickFileBtn: HTMLButtonElement;
  private readonly clearFileBtn: HTMLButtonElement;
  private readonly clearPasteBtn: HTMLButtonElement;
  private readonly filePathInput: HTMLInputElement;
  private readonly fileDatalist: HTMLDataListElement;
  private readonly fileList: HTMLElement;
  private readonly fileCount: HTMLElement;
  private readonly folderLabel: HTMLElement;
  private readonly folderButtons: HTMLElement;
  private readonly folderNote: HTMLElement;
  private readonly textarea: HTMLTextAreaElement;
  private readonly charCounter: HTMLElement;
  /** 上限に達したときの知らせを出しているか（次の変更で消す） */
  private limitNotice = false;

  constructor(options: SpecViewOptions) {
    this.messages = options.messages;
    this.onChange = options.onChange;
    this.onFileSelect = options.onFileSelect;
    this.onPickFile = options.onPickFile;
    this.onPickFolderFiles = options.onPickFolderFiles;
    this.onFolderFileSelect = options.onFolderFileSelect;

    this.root = document.createElement('div');
    this.root.className = 'spec-view-root';
    this.root.style.display = 'none';

    // 内部状態用の隠しチェックボックス（後方互換用）
    this.toggleCheckbox = document.createElement('input');
    this.toggleCheckbox.type = 'checkbox';
    this.toggleCheckbox.className = 'spec-toggle-checkbox';
    this.toggleCheckbox.checked = false;
    this.toggleCheckbox.style.display = 'none';
    this.toggleCheckbox.addEventListener('change', () => {
      this.enabled = this.toggleCheckbox.checked;
      this.updateVisibility();
      this.notifyChange();
    });
    this.root.appendChild(this.toggleCheckbox);

    // ヘッダー行: タイトル（左）とタブ切り替え（右）
    const headerRow = document.createElement('div');
    headerRow.className = 'spec-card-header';

    this.cardTitle = document.createElement('span');
    this.cardTitle.className = 'spec-card-title';
    this.cardTitle.textContent = this.messages.specView.cardTitle;
    headerRow.appendChild(this.cardTitle);

    // タブバー
    const tabBar = document.createElement('div');
    tabBar.className = 'spec-tab-bar';

    this.tabFileBtn = document.createElement('button');
    this.tabFileBtn.type = 'button';
    this.tabFileBtn.className = 'spec-tab-btn active';
    this.tabFileBtn.textContent = this.messages.specView.tabFile;
    this.tabFileBtn.addEventListener('click', () => this.setMode('file'));

    this.tabPasteBtn = document.createElement('button');
    this.tabPasteBtn.type = 'button';
    this.tabPasteBtn.className = 'spec-tab-btn';
    this.tabPasteBtn.textContent = this.messages.specView.tabPaste;
    this.tabPasteBtn.addEventListener('click', () => this.setMode('paste'));

    tabBar.appendChild(this.tabFileBtn);
    tabBar.appendChild(this.tabPasteBtn);
    headerRow.appendChild(tabBar);
    this.root.appendChild(headerRow);

    // パネルコンテナ
    this.container = document.createElement('div');
    this.container.className = 'spec-container';
    this.container.style.display = 'none';

    // 1. ファイル選択パネル（追加の行 ＋ 指定済みの一覧）
    this.filePanel = document.createElement('div');
    this.filePanel.className = 'spec-panel spec-file-panel';

    const addRow = document.createElement('div');
    addRow.className = 'spec-file-add-row';

    // ファイル選択ダイアログ呼び出しボタン
    this.pickFileBtn = document.createElement('button');
    this.pickFileBtn.type = 'button';
    this.pickFileBtn.className = 'spec-file-btn';
    this.pickFileBtn.textContent = this.messages.specView.pickFile;
    this.pickFileBtn.title = this.messages.specView.pickFileTitle;
    this.pickFileBtn.addEventListener('click', async () => {
      if (this.onPickFile) {
        const picked = await this.onPickFile();
        if (picked) await this.addPicked(picked, 'file');
      }
    });

    // パス直接入力欄（datalist でリポジトリ内候補もサジェスト）。確定（Enter・候補の選択）で一覧に足す
    const datalistId = `spec-files-${Math.random().toString(36).slice(2, 8)}`;
    this.fileDatalist = document.createElement('datalist');
    this.fileDatalist.id = datalistId;

    this.filePathInput = document.createElement('input');
    this.filePathInput.type = 'text';
    this.filePathInput.className = 'spec-file-path-display';
    this.filePathInput.placeholder = this.messages.specView.filePathPlaceholder;
    this.filePathInput.setAttribute('list', datalistId);
    this.filePathInput.addEventListener('change', async () => {
      const v = this.filePathInput.value;
      this.filePathInput.value = '';
      await this.addFile(v);
    });

    const clearFileBtn = document.createElement('button');
    clearFileBtn.type = 'button';
    clearFileBtn.className = 'spec-clear-btn spec-file-clear-btn';
    clearFileBtn.textContent = this.messages.specView.clearButton;
    clearFileBtn.title = this.messages.specView.clearSelectionTitle;
    this.clearFileBtn = clearFileBtn;
    clearFileBtn.addEventListener('click', () => {
      this.clearFile();
    });

    addRow.appendChild(this.pickFileBtn);
    addRow.appendChild(this.filePathInput);
    addRow.appendChild(this.fileDatalist);
    addRow.appendChild(clearFileBtn);
    this.filePanel.appendChild(addRow);

    // 設計書フォルダ（リポジトリの外）: 登録したフォルダごとの、追加ボタン（ダイアログで複数選ぶ）。登録・解除は、設定の「リポジトリ」
    const folderRow = document.createElement('div');
    folderRow.className = 'spec-folder-row';
    this.folderLabel = document.createElement('span');
    this.folderLabel.className = 'spec-folder-label';
    this.folderButtons = document.createElement('span');
    this.folderButtons.className = 'spec-folder-buttons';
    folderRow.appendChild(this.folderLabel);
    folderRow.appendChild(this.folderButtons);
    this.filePanel.appendChild(folderRow);
    this.folderNote = document.createElement('div');
    this.folderNote.className = 'spec-folder-note';
    this.filePanel.appendChild(this.folderNote);

    this.fileList = document.createElement('div');
    this.fileList.className = 'spec-file-list';
    this.filePanel.appendChild(this.fileList);

    this.fileCount = document.createElement('div');
    this.fileCount.className = 'spec-file-count';
    this.filePanel.appendChild(this.fileCount);
    this.container.appendChild(this.filePanel);

    // 2. 貼り付けパネル（貼り付けは 1 件）
    this.pastePanel = document.createElement('div');
    this.pastePanel.className = 'spec-panel spec-paste-panel';
    this.pastePanel.style.display = 'none';

    this.textarea = document.createElement('textarea');
    this.textarea.className = 'spec-textarea';
    this.textarea.placeholder = this.messages.specView.pasteAreaPlaceholder;
    this.textarea.rows = 4;
    this.textarea.addEventListener('input', () => {
      this.pasteText = this.textarea.value;
      this.updateCharCounter();
      this.notifyChange();
    });

    const pasteFooter = document.createElement('div');
    pasteFooter.className = 'spec-paste-footer';

    this.charCounter = document.createElement('span');
    this.charCounter.className = 'spec-char-counter';

    const clearPasteBtn = document.createElement('button');
    clearPasteBtn.type = 'button';
    clearPasteBtn.className = 'spec-clear-btn spec-paste-clear-btn';
    clearPasteBtn.textContent = this.messages.specView.clearButton;
    clearPasteBtn.title = this.messages.specView.clearInputTitle;
    this.clearPasteBtn = clearPasteBtn;
    clearPasteBtn.addEventListener('click', () => {
      this.pasteText = '';
      this.textarea.value = '';
      this.updateCharCounter();
      this.notifyChange();
    });

    pasteFooter.appendChild(this.charCounter);
    pasteFooter.appendChild(clearPasteBtn);

    this.pastePanel.appendChild(this.textarea);
    this.pastePanel.appendChild(pasteFooter);
    this.container.appendChild(this.pastePanel);

    this.root.appendChild(this.container);

    this.renderFileOptions();
    this.renderItems();
    this.renderFolder();
    this.updateCharCounter();
  }

  public setEnabled(enabled: boolean): void {
    this.enabled = enabled;
    this.toggleCheckbox.checked = enabled;
    this.updateVisibility();
    this.notifyChange();
  }

  public isEnabled(): boolean {
    return this.enabled;
  }

  /** リポジトリ内の候補。一覧に入っていないファイル（別のリポジトリのもの）は、外す */
  public setFiles(files: string[]): void {
    this.files = [...files];
    this.renderFileOptions();
    const kept = this.items.filter((it) => it.origin === 'folder' || this.files.includes(it.path));
    if (kept.length !== this.items.length) {
      this.items = kept;
      this.renderItems();
    }
    this.notifyChange();
  }

  public setMode(mode: 'file' | 'paste'): void {
    this.mode = mode;
    if (mode === 'file') {
      this.tabFileBtn.classList.add('active');
      this.tabPasteBtn.classList.remove('active');
      this.filePanel.style.display = '';
      this.pastePanel.style.display = 'none';
    } else {
      this.tabFileBtn.classList.remove('active');
      this.tabPasteBtn.classList.add('active');
      this.filePanel.style.display = 'none';
      this.pastePanel.style.display = '';
    }
    this.notifyChange();
  }

  /** 実行に渡す、基準の文書の指定（指定した順）。ファイルのときは複数、貼り付けのときは 1 件 */
  public getParams(): SpecParam[] {
    if (!this.enabled) {
      return [];
    }
    if (this.mode === 'file') {
      return this.items.map((it) => ({
        source_type: it.origin,
        file_path: it.path,
        section: it.section || null,
      }));
    }
    const trimmed = this.pasteText.trim();
    return trimmed ? [{ source_type: 'paste' as const, paste_text: trimmed }] : [];
  }

  /** 文字数の上限。表示中のリポジトリで実際に効く設定の値を、呼び出し側が渡す（検査するのは Rust。ここは表示と、実行ボタンの可否） */
  public setMaxChars(max: number): void {
    if (max === this.maxChars) return;
    this.maxChars = max;
    this.updateCharCounter();
    this.notifyChange();
  }

  public isValid(): boolean {
    if (!this.enabled) {
      return true;
    }
    if (this.mode === 'file') {
      return this.items.length >= 1 && this.items.length <= MAX_SPEC_FILES;
    }
    const chars = this.pasteText.trim().length;
    return chars > 0 && chars <= this.maxChars;
  }

  /** ファイルを 1 件、一覧に足す。同じファイル（節を選ぶ前のもの）が既にあるときと、上限のときは、足さない */
  public async addFile(filePath: string, from: SpecOrigin = 'file'): Promise<void> {
    // 「ファイルを選択…」やパス入力で、登録した設計書フォルダの中の絶対パスが来たら、設計書フォルダのファイルとして足す。
    // リポジトリの中のファイルは、呼び出し側が相対パスにして渡すので、ここには当たらない
    const origin: SpecOrigin = from === 'file' && this.folderOf(filePath.trim()) !== null ? 'folder' : from;
    const path = filePath.trim();
    if (!path) {
      return;
    }
    if (this.hasItem(origin, path)) {
      return;
    }
    if (this.items.length >= MAX_SPEC_FILES) {
      this.limitNotice = true;
      this.renderCount();
      return;
    }
    this.limitNotice = false;
    const item: SpecItem = { origin, path, section: '', sections: [] };
    this.items.push(item);
    this.renderItems();
    this.notifyChange();
    const loadSections = origin === 'folder' ? this.onFolderFileSelect : this.onFileSelect;
    if (loadSections) {
      try {
        const loaded = (await loadSections(path)) ?? [];
        if (this.items.includes(item)) item.sections = loaded;
      } catch (e) {
        console.error('Failed to load sections for spec file', e);
        // 読んでいるあいだに外されていたら、何も知らせない。残っていれば、節を選べない理由を、利用者に見せる
        if (origin === 'folder' && this.items.includes(item)) {
          this.folderMessage = this.messages.specView.folderSectionsFailed(path, String(e));
          this.renderFolder();
        }
      }
      // 読んでいるあいだに、外されていたら、何もしない
      if (this.items.includes(item)) {
        this.renderItems();
      }
    }
  }

  public removeFile(index: number): void {
    if (index < 0 || index >= this.items.length) {
      return;
    }
    this.items.splice(index, 1);
    this.limitNotice = false;
    this.renderItems();
    this.notifyChange();
  }

  public setSection(index: number, section: string): void {
    const it = this.items[index];
    if (!it) {
      return;
    }
    it.section = section;
    this.notifyChange();
  }

  public clearFile(): void {
    this.items = [];
    this.limitNotice = false;
    this.filePathInput.value = '';
    this.renderItems();
    this.notifyChange();
  }

  public setDisabled(disabled: boolean): void {
    this.disabled = disabled;
    this.toggleCheckbox.disabled = disabled;
    this.tabFileBtn.disabled = disabled;
    this.tabPasteBtn.disabled = disabled;
    this.pickFileBtn.disabled = disabled;
    this.filePathInput.disabled = disabled;
    this.clearFileBtn.disabled = disabled;
    this.textarea.disabled = disabled;
    this.renderItems();
    this.renderFolder();
  }

  public clear(): void {
    this.clearFile();
    this.pasteText = '';
    this.textarea.value = '';
    this.updateCharCounter();
    this.notifyChange();
  }

  public setMessages(messages: Messages): void {
    this.messages = messages;
    this.cardTitle.textContent = this.messages.specView.cardTitle;
    this.tabFileBtn.textContent = this.messages.specView.tabFile;
    this.tabPasteBtn.textContent = this.messages.specView.tabPaste;
    this.pickFileBtn.textContent = this.messages.specView.pickFile;
    this.pickFileBtn.title = this.messages.specView.pickFileTitle;
    this.filePathInput.placeholder = this.messages.specView.filePathPlaceholder;
    this.clearFileBtn.textContent = this.messages.specView.clearButton;
    this.clearFileBtn.title = this.messages.specView.clearSelectionTitle;
    this.textarea.placeholder = this.messages.specView.pasteAreaPlaceholder;
    this.clearPasteBtn.textContent = this.messages.specView.clearButton;
    this.clearPasteBtn.title = this.messages.specView.clearInputTitle;
    this.renderFileOptions();
    this.renderItems();
    this.renderFolder();
    this.updateCharCounter();
  }

  /** 登録した設計書フォルダの一覧を、画面に反映する。登録から外れたフォルダの設計書は、指定から外す（一覧を読めなかったときは、外さない） */
  public setFolders(list: SpecFolderList): void {
    this.folders = list.folders.map((f) => ({ ...f }));
    this.foldersError = list.error;
    this.folderMessage = '';
    let removed = false;
    if (list.error === null) {
      const kept = this.items.filter((it) => it.origin !== 'folder' || this.folderOf(it.path) !== null);
      removed = kept.length !== this.items.length;
      this.items = kept;
    }
    // フォルダが読めないとき（error）は、指定を外さず、そのまま残す。実行のときに、理由つきで断られる
    if (removed) this.limitNotice = false;
    this.renderItems();
    this.renderFolder();
    // 指定が変わったときだけ知らせる（変わらないのに知らせると、呼び出し側が描き直して、読み込みが重なる）
    if (removed) this.notifyChange();
  }

  /** 設計書フォルダの設計書（絶対パス）が入っている、登録したフォルダ（無ければ null） */
  private folderOf(path: string): SpecFolderInfo | null {
    return this.folders.find((f) => insideFolder(f.folder, path)) ?? null;
  }

  /** 一覧に出す名前: 設計書フォルダの設計書は「フォルダ名/中のパス」、リポジトリ内は、そのまま */
  private itemLabel(it: SpecItem): string {
    if (it.origin !== 'folder') return it.path;
    const f = this.folderOf(it.path);
    if (!f) return it.path;
    const root = trimTrailingSeparators(f.folder);
    return `${baseName(f.folder)}${it.path.slice(root.length)}`;
  }

  /** ファイル選択のダイアログ（設計書フォルダを開く）で選んだ設計書を、まとめて足す（上限まで。入りきらない分は、知らせる） */
  private async pickFolderFiles(folder: string): Promise<void> {
    if (!this.onPickFolderFiles) return;
    let picked: string[] | null;
    try {
      picked = await this.onPickFolderFiles(folder);
    } catch (e) {
      this.folderMessage = String(e);
      this.renderFolder();
      return;
    }
    if (!picked) return;
    await this.addPicked(picked, 'folder');
  }

  /** 同じ出どころ・同じパスの、節を選んでいない指定が、もうあるか */
  private hasItem(origin: SpecOrigin, path: string): boolean {
    return this.items.some((it) => it.origin === origin && it.path === path && !it.section);
  }

  /** ダイアログで選んだ設計書を、まとめて足す（重複・指定済みは除く。上限まで。入りきらない分は、知らせる） */
  private async addPicked(picked: string[], origin: SpecOrigin): Promise<void> {
    const has = (p: string) => this.hasItem(origin, p.trim());
    const wanted = picked.filter((p, i) => picked.indexOf(p) === i && !has(p));
    // 選び終わった時点の残り枠で数える（ダイアログを開いているあいだに、ほかの設計書が増えていても、超えない）
    const paths = wanted.slice(0, Math.max(0, MAX_SPEC_FILES - this.items.length));
    this.folderMessage = paths.length < wanted.length
      ? this.messages.specView.folderAddTruncated(paths.length, wanted.length, MAX_SPEC_FILES)
      : '';
    this.renderFolder();
    await Promise.all(paths.map((p) => this.addFile(p, origin)));
  }

  private updateVisibility(): void {
    this.root.style.display = this.enabled ? '' : 'none';
    this.container.style.display = this.enabled ? '' : 'none';
  }

  private renderFileOptions(): void {
    this.fileDatalist.innerHTML = '';
    for (const f of this.files) {
      const opt = document.createElement('option');
      opt.value = f;
      this.fileDatalist.appendChild(opt);
    }
  }

  /** 指定済みの一覧を描き直す（1 行 = ファイル名・節の選択・外すボタン） */
  private renderItems(): void {
    this.fileList.innerHTML = '';
    this.items.forEach((it, index) => {
      const row = document.createElement('div');
      row.className = 'spec-file-item';

      const name = document.createElement('span');
      name.className = 'spec-file-item-name';
      name.textContent = this.itemLabel(it);
      name.title = it.path;
      row.appendChild(name);

      if (it.origin === 'folder') {
        const badge = document.createElement('span');
        badge.className = 'spec-file-origin';
        badge.textContent = this.messages.specView.folderBadge;
        row.appendChild(badge);
      }

      if (it.sections.length > 0) {
        const select = document.createElement('select');
        select.className = 'spec-section-select';
        select.disabled = this.disabled;
        const whole = document.createElement('option');
        whole.value = '';
        whole.textContent = this.messages.specView.allSections;
        select.appendChild(whole);
        for (const sec of it.sections) {
          const opt = document.createElement('option');
          opt.value = sec.title;
          opt.textContent = `${'　'.repeat(Math.max(0, sec.level - 1))}${sec.title}`;
          select.appendChild(opt);
        }
        select.value = it.section;
        select.addEventListener('change', () => this.setSection(index, select.value));
        row.appendChild(select);
      }

      const remove = document.createElement('button');
      remove.type = 'button';
      remove.className = 'spec-clear-btn spec-file-remove-btn';
      remove.textContent = this.messages.specView.removeFile;
      remove.disabled = this.disabled;
      remove.addEventListener('click', () => this.removeFile(index));
      row.appendChild(remove);

      this.fileList.appendChild(row);
    });
    this.renderCount();
  }

  /** 設計書フォルダの行（登録したフォルダごとのボタン）と、知らせを描き直す */
  private renderFolder(): void {
    const m = this.messages.specView;
    this.folderLabel.textContent = `${m.folderLabel}:`;
    this.folderButtons.innerHTML = '';
    for (const f of this.folders) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'spec-file-btn spec-folder-add-btn';
      btn.textContent = m.folderAdd(baseName(f.folder));
      btn.title = `${f.folder}\n${m.folderAddTitle}`;
      btn.disabled = this.disabled || f.error !== null || !this.onPickFolderFiles;
      btn.addEventListener('click', () => void this.pickFolderFiles(f.folder));
      this.folderButtons.appendChild(btn);
    }

    this.folderNote.innerHTML = '';
    const notes: string[] = [];
    if (this.folderMessage) notes.push(this.folderMessage);
    if (this.foldersError) notes.push(this.foldersError);
    for (const f of this.folders) if (f.error) notes.push(`${f.folder}: ${f.error}`);
    if (this.folders.length === 0 && this.foldersError === null) notes.push(m.folderNotSetHint);
    for (const n of notes) {
      const line = document.createElement('div');
      line.textContent = n;
      this.folderNote.appendChild(line);
    }
    this.folderNote.style.display = notes.length > 0 ? '' : 'none';
  }

  private renderCount(): void {
    if (this.limitNotice) {
      this.fileCount.textContent = this.messages.specView.maxFilesReached(MAX_SPEC_FILES);
      this.fileCount.classList.add('over-limit');
    } else {
      this.fileCount.textContent = this.items.length > 0 ? this.messages.specView.addedCount(this.items.length, MAX_SPEC_FILES) : '';
      this.fileCount.classList.remove('over-limit');
    }
  }

  private updateCharCounter(): void {
    const chars = this.pasteText.length;
    const estTokens = Math.ceil(chars / 2);
    if (chars > this.maxChars) {
      this.charCounter.textContent = this.messages.specView.charCountOver(chars, this.maxChars);
      this.charCounter.classList.add('over-limit');
    } else {
      this.charCounter.textContent = this.messages.specView.charCount(chars, estTokens);
      this.charCounter.classList.remove('over-limit');
    }
  }

  private notifyChange(): void {
    if (this.onChange) {
      this.onChange(this.getParams(), this.isValid());
    }
  }
}
