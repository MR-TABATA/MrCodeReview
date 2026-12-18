import type { Messages } from './locales';
import type { SectionMeta, SpecFolderListing, SpecParam } from './types';

/** 貼り付けた文書、または 1 つのファイル（の節）の文字数の上限。合計の上限は、実行のときにバックエンドが確かめる */
export const MAX_SPEC_CHARS = 30_000;
/** ファイルで指定できる設計書の件数の上限（バックエンドの `MAX_SPEC_FILES` と同じ） */
export const MAX_SPEC_FILES = 5;

export interface SpecViewOptions {
  messages: Messages;
  onChange?: (params: SpecParam[], valid: boolean) => void;
  onFileSelect?: (filePath: string) => Promise<SectionMeta[]>;
  onPickFile?: () => Promise<string | null>;
  /** 設計書フォルダ（リポジトリの外）を選んで保存し、その一覧を返す。選ぶのをやめたら null */
  onPickFolder?: () => Promise<SpecFolderListing | null>;
  /** 設計書フォルダの設定を解除して、その一覧（未設定）を返す */
  onClearFolder?: () => Promise<SpecFolderListing>;
  /** 設計書フォルダの中の 1 ファイルの、見出し（節）の一覧 */
  onFolderFileSelect?: (filePath: string) => Promise<SectionMeta[]>;
}

/** どこの設計書か: リポジトリの中（file）か、設計書フォルダ（リポジトリの外。folder）か */
type SpecOrigin = 'file' | 'folder';

const EMPTY_FOLDER: SpecFolderListing = { folder: null, files: [], skipped: [], error: null };

/** 指定した設計書ファイル 1 件。節は、ファイルごとに選ぶ */
interface SpecItem {
  origin: SpecOrigin;
  path: string;
  section: string;
  sections: SectionMeta[];
}

export class SpecView {
  public readonly root: HTMLElement;
  private messages: Messages;
  private readonly onChange?: (params: SpecParam[], valid: boolean) => void;
  private readonly onFileSelect?: (filePath: string) => Promise<SectionMeta[]>;
  private readonly onPickFile?: () => Promise<string | null>;
  private readonly onPickFolder?: () => Promise<SpecFolderListing | null>;
  private readonly onClearFolder?: () => Promise<SpecFolderListing>;
  private readonly onFolderFileSelect?: (filePath: string) => Promise<SectionMeta[]>;

  private enabled: boolean = false;
  private disabled: boolean = false;
  private mode: 'file' | 'paste' = 'file';
  private files: string[] = [];
  private items: SpecItem[] = [];
  private pasteText: string = '';
  private folder: SpecFolderListing = { ...EMPTY_FOLDER };
  private folderOpen: boolean = false;
  private folderChecked: Set<string> = new Set();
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
  private readonly pickFolderBtn: HTMLButtonElement;
  private readonly clearFolderBtn: HTMLButtonElement;
  private readonly addFolderBtn: HTMLButtonElement;
  private readonly folderPanel: HTMLElement;
  private readonly folderNote: HTMLElement;
  private readonly folderChecks: HTMLElement;
  /** 一覧のチェックボックス（設計書フォルダからの相対パス → 要素）。押すたびに作り直さず、状態だけを更新する（スクロールを保つ） */
  private folderBoxes: Map<string, HTMLInputElement> = new Map();
  private readonly folderAddSelectedBtn: HTMLButtonElement;
  private readonly folderCloseBtn: HTMLButtonElement;
  private readonly textarea: HTMLTextAreaElement;
  private readonly charCounter: HTMLElement;
  /** 上限に達したときの知らせを出しているか（次の変更で消す） */
  private limitNotice = false;

  constructor(options: SpecViewOptions) {
    this.messages = options.messages;
    this.onChange = options.onChange;
    this.onFileSelect = options.onFileSelect;
    this.onPickFile = options.onPickFile;
    this.onPickFolder = options.onPickFolder;
    this.onClearFolder = options.onClearFolder;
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
        if (picked) {
          await this.addFile(picked);
        }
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

    // 設計書フォルダ（リポジトリの外）: 場所・選ぶ・解除・フォルダから追加
    const folderRow = document.createElement('div');
    folderRow.className = 'spec-folder-row';
    this.folderLabel = document.createElement('span');
    this.folderLabel.className = 'spec-folder-label';
    this.pickFolderBtn = document.createElement('button');
    this.pickFolderBtn.type = 'button';
    this.pickFolderBtn.className = 'spec-file-btn spec-folder-pick-btn';
    this.pickFolderBtn.addEventListener('click', () => void this.pickFolder());
    this.clearFolderBtn = document.createElement('button');
    this.clearFolderBtn.type = 'button';
    this.clearFolderBtn.className = 'spec-clear-btn spec-folder-clear-btn';
    this.clearFolderBtn.addEventListener('click', () => void this.clearFolder());
    this.addFolderBtn = document.createElement('button');
    this.addFolderBtn.type = 'button';
    this.addFolderBtn.className = 'spec-file-btn spec-folder-add-btn';
    this.addFolderBtn.addEventListener('click', () => {
      this.folderOpen = !this.folderOpen;
      this.renderFolder();
    });
    folderRow.appendChild(this.folderLabel);
    folderRow.appendChild(this.pickFolderBtn);
    folderRow.appendChild(this.addFolderBtn);
    folderRow.appendChild(this.clearFolderBtn);
    this.filePanel.appendChild(folderRow);

    this.folderPanel = document.createElement('div');
    this.folderPanel.className = 'spec-folder-panel';
    this.folderNote = document.createElement('div');
    this.folderNote.className = 'spec-folder-note';
    this.folderChecks = document.createElement('div');
    this.folderChecks.className = 'spec-folder-checks';
    const folderActions = document.createElement('div');
    folderActions.className = 'spec-folder-actions';
    this.folderAddSelectedBtn = document.createElement('button');
    this.folderAddSelectedBtn.type = 'button';
    this.folderAddSelectedBtn.className = 'spec-file-btn spec-folder-add-selected-btn';
    this.folderAddSelectedBtn.addEventListener('click', () => void this.addCheckedFolderFiles());
    this.folderCloseBtn = document.createElement('button');
    this.folderCloseBtn.type = 'button';
    this.folderCloseBtn.className = 'spec-clear-btn spec-folder-close-btn';
    this.folderCloseBtn.addEventListener('click', () => {
      this.folderOpen = false;
      this.renderFolder();
    });
    folderActions.appendChild(this.folderAddSelectedBtn);
    folderActions.appendChild(this.folderCloseBtn);
    this.folderPanel.appendChild(this.folderNote);
    this.folderPanel.appendChild(this.folderChecks);
    this.folderPanel.appendChild(folderActions);
    this.filePanel.appendChild(this.folderPanel);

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

  public isValid(): boolean {
    if (!this.enabled) {
      return true;
    }
    if (this.mode === 'file') {
      return this.items.length >= 1 && this.items.length <= MAX_SPEC_FILES;
    }
    const chars = this.pasteText.trim().length;
    return chars > 0 && chars <= MAX_SPEC_CHARS;
  }

  /** ファイルを 1 件、一覧に足す。同じファイル（節を選ぶ前のもの）が既にあるときと、上限のときは、足さない */
  public async addFile(filePath: string, origin: SpecOrigin = 'file'): Promise<void> {
    const path = filePath.trim();
    if (!path) {
      return;
    }
    if (this.items.some((it) => it.origin === origin && it.path === path && !it.section)) {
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

  /** いま設定されている設計書フォルダ（未設定なら null） */
  public currentFolder(): string | null {
    return this.folder.folder;
  }

  /** 設計書フォルダの状態と一覧を、画面に反映する。フォルダが変わったら、そこから指定していた設計書は外す */
  public setFolder(listing: SpecFolderListing): void {
    const changed = listing.folder !== this.folder.folder;
    this.folder = { folder: listing.folder, files: [...listing.files], skipped: [...listing.skipped], error: listing.error };
    this.folderMessage = '';
    let removed = false;
    if (changed || !listing.folder) {
      this.folderChecked.clear();
      this.folderOpen = false;
      const kept = this.items.filter((it) => it.origin !== 'folder');
      removed = kept.length !== this.items.length;
      this.items = kept;
    } else if (!listing.error) {
      // 一覧から消えた設計書は外す（読めないとき〔error〕は、そのまま残し、実行のときに、理由つきで断られる）
      const kept = this.items.filter((it) => it.origin !== 'folder' || this.folder.files.includes(it.path));
      removed = kept.length !== this.items.length;
      this.items = kept;
      for (const p of [...this.folderChecked]) {
        if (!this.folder.files.includes(p)) this.folderChecked.delete(p);
      }
    }
    if (removed) this.limitNotice = false;
    this.renderItems();
    this.renderFolder();
    this.notifyChange();
  }

  private async pickFolder(): Promise<void> {
    if (!this.onPickFolder) return;
    try {
      const listing = await this.onPickFolder();
      if (listing) this.setFolder(listing);
    } catch (e) {
      this.folderMessage = String(e);
      this.renderFolder();
    }
  }

  private async clearFolder(): Promise<void> {
    if (!this.onClearFolder) return;
    try {
      this.setFolder(await this.onClearFolder());
    } catch (e) {
      this.folderMessage = String(e);
      this.renderFolder();
    }
  }

  /** 設計書フォルダの一覧で、チェックしたものを、まとめて足す（上限まで。足りない分は、知らせる） */
  private async addCheckedFolderFiles(): Promise<void> {
    const wanted = this.folder.files.filter((p) => this.folderChecked.has(p) && !this.hasFolderItem(p));
    // 押した時点の残り枠で数える（チェックしたあとに、ほかの設計書が増えていても、超えない）
    const paths = wanted.slice(0, Math.max(0, MAX_SPEC_FILES - this.items.length));
    this.folderChecked.clear();
    this.folderOpen = false;
    this.folderMessage = paths.length < wanted.length
      ? this.messages.specView.folderAddTruncated(paths.length, wanted.length, MAX_SPEC_FILES)
      : '';
    this.renderFolder();
    await Promise.all(paths.map((p) => this.addFile(p, 'folder')));
  }

  private hasFolderItem(path: string): boolean {
    return this.items.some((it) => it.origin === 'folder' && it.path === path && !it.section);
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
      name.textContent = it.path;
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

  /** 設計書フォルダの行（場所・ボタン）と、フォルダから追加する一覧を描き直す */
  private renderFolder(): void {
    const m = this.messages.specView;
    const hasFolder = this.folder.folder !== null;
    this.folderLabel.textContent = `${m.folderLabel}: ${this.folder.folder ?? m.folderNotSet}`;
    this.folderLabel.title = this.folder.folder ?? '';
    this.pickFolderBtn.textContent = m.folderPick;
    this.pickFolderBtn.title = m.folderPickTitle;
    this.pickFolderBtn.disabled = this.disabled || !this.onPickFolder;
    this.clearFolderBtn.textContent = m.folderClear;
    this.clearFolderBtn.title = m.folderClearTitle;
    this.clearFolderBtn.style.display = hasFolder ? '' : 'none';
    this.clearFolderBtn.disabled = this.disabled;
    this.addFolderBtn.textContent = m.folderAdd;
    this.addFolderBtn.title = m.folderAddTitle;
    this.addFolderBtn.style.display = hasFolder ? '' : 'none';
    this.addFolderBtn.disabled = this.disabled || this.folder.error !== null;
    this.folderCloseBtn.textContent = m.folderClose;

    // 一覧の上の知らせ（操作の失敗・読めない理由・飛ばした場所・空）
    this.folderNote.innerHTML = '';
    const notes: string[] = [];
    if (this.folderMessage) notes.push(this.folderMessage);
    if (this.folder.error) notes.push(this.folder.error);
    if (hasFolder && !this.folder.error && this.folder.files.length === 0) notes.push(m.folderListEmpty);
    if (this.folder.skipped.length > 0) notes.push(m.folderSkipped(this.folder.skipped.length, this.folder.skipped.join(', ')));
    for (const n of notes) {
      const line = document.createElement('div');
      line.textContent = n;
      this.folderNote.appendChild(line);
    }
    // 失敗や読めない理由は、フォルダの一覧を開いていなくても見えるよう、行の下に出す
    const showNote = notes.length > 0;
    this.folderNote.style.display = showNote ? '' : 'none';

    const open = this.folderOpen && hasFolder && !this.folder.error;
    this.folderPanel.style.display = open || showNote ? '' : 'none';
    this.folderChecks.style.display = open ? '' : 'none';
    this.folderAddSelectedBtn.style.display = open ? '' : 'none';
    this.folderCloseBtn.style.display = open ? '' : 'none';
    this.folderChecks.innerHTML = '';
    this.folderBoxes = new Map();
    if (!open) return;
    for (const file of this.folder.files) {
      const label = document.createElement('label');
      label.className = 'spec-folder-check';
      const box = document.createElement('input');
      box.type = 'checkbox';
      box.addEventListener('change', () => {
        if (box.checked) this.folderChecked.add(file);
        else this.folderChecked.delete(file);
        this.syncFolderChecks();
      });
      const text = document.createElement('span');
      text.textContent = file;
      text.title = file;
      label.appendChild(box);
      label.appendChild(text);
      this.folderChecks.appendChild(label);
      this.folderBoxes.set(file, box);
    }
    this.syncFolderChecks();
  }

  /** 一覧のチェックの状態・押せるか・「追加」ボタンの件数を、いまの状態にそろえる（一覧は作り直さない） */
  private syncFolderChecks(): void {
    const newlyChecked = [...this.folderChecked].filter((p) => !this.hasFolderItem(p)).length;
    // 上限（件数）に達したら、残りのチェックは、押せなくする
    const room = MAX_SPEC_FILES - this.items.length - newlyChecked;
    for (const [file, box] of this.folderBoxes) {
      const already = this.hasFolderItem(file);
      const checked = already || this.folderChecked.has(file);
      box.checked = checked;
      box.disabled = this.disabled || already || (!checked && room <= 0);
    }
    this.folderAddSelectedBtn.textContent = this.messages.specView.folderAddSelected(newlyChecked);
    this.folderAddSelectedBtn.disabled = this.disabled || newlyChecked === 0;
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
    if (chars > MAX_SPEC_CHARS) {
      this.charCounter.textContent = this.messages.specView.charCountOver(chars, MAX_SPEC_CHARS);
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
