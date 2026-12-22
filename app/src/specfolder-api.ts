// 設計書フォルダ（リポジトリの外。全体で最大 3 個登録）の、画面とバックエンド（Tauri のコマンド）をつなぐ部分。
// フォルダ・ファイルは、画面からパスを渡して登録・指定しない: 選ぶダイアログは Rust 側で開き、画面は、選んだ結果だけを受け取る
// （画面で不正なスクリプトが動いても、任意のフォルダを設計書フォルダにして、中の文書を読み出させないため）。
import type { SectionMeta, SpecFolderInfo, SpecFolderList } from './types';

export type Invoke = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

/** 登録できる設計書フォルダの数（バックエンドの `spec_folder::MAX_FOLDERS` と同じ） */
export const MAX_SPEC_FOLDERS = 3;

/** ファイル選択で得た絶対パスを、リポジトリの中のものだけ、リポジトリからの相対パスにする。名前が前方一致するだけの別のフォルダ（`repo-docs`）は、中ではない */
export function repoRelative(repo: string, path: string): string {
  if (!repo) return path;
  const root = repo.replace(/[/\\]+$/, '');
  return path.startsWith(`${root}/`) ? path.slice(root.length + 1) : path;
}

export const emptyFolderList = (): SpecFolderList => ({ folders: [], error: null });

export function createSpecFolderApi(invoke: Invoke) {
  return {
    /** 登録した設計書フォルダの一覧。取れなかったときは、空（未登録）にせず、理由つきで返す */
    list: async (): Promise<SpecFolderList> => {
      try {
        return { folders: (await invoke<SpecFolderInfo[] | null>('list_spec_folders')) ?? [], error: null };
      } catch (e) {
        return { folders: [], error: String(e) };
      }
    },
    /** フォルダを選んで登録する（設定の画面）。登録後の一覧を返す。やめたら null。失敗は、そのまま投げる */
    add: async (): Promise<SpecFolderInfo[] | null> => await invoke<SpecFolderInfo[] | null>('add_spec_folder'),
    /** 登録を外す。登録後の一覧を返す。失敗は、そのまま投げる（画面は、登録を残して、理由を出す） */
    remove: async (folder: string): Promise<SpecFolderInfo[]> => (await invoke<SpecFolderInfo[]>('remove_spec_folder', { folder })) ?? [],
    /** 登録したフォルダを開いたダイアログで、設計書を（複数）選ぶ。絶対パス。やめたら null。失敗は、そのまま投げる */
    pickFiles: async (folder: string): Promise<string[] | null> => await invoke<string[] | null>('pick_spec_folder_files', { folder }),
    /** フォルダの中の 1 ファイル（絶対パス）の節。取れなかったときは、投げる（画面が、理由を出す） */
    sections: async (path: string): Promise<SectionMeta[]> => {
      if (!path) return [];
      return await invoke<SectionMeta[]>('list_spec_folder_sections', { path });
    },
  };
}
