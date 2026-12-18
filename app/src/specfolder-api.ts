// 設計書フォルダ（リポジトリの外）の、画面とバックエンド（Tauri のコマンド）をつなぐ部分。
// フォルダは、画面からパスを渡して保存しない: 選ぶダイアログは Rust 側で開き、画面は、選んだ結果の一覧だけを受け取る
// （画面で不正なスクリプトが動いても、任意のフォルダを設計書フォルダにして、中の文書を読み出させないため）。
import type { SectionMeta, SpecFolderListing } from './types';

export type Invoke = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

export const emptyFolderListing = (): SpecFolderListing => ({ folder: null, files: [], skipped: [], error: null });

export function createSpecFolderApi(invoke: Invoke, getRepo: () => string | null) {
  return {
    /** フォルダを選んで保存する。やめたら null。リポジトリが無ければ、何も呼ばず null */
    pick: async (): Promise<SpecFolderListing | null> => {
      const repo = getRepo();
      if (!repo) return null;
      return await invoke<SpecFolderListing | null>('pick_spec_folder', { repo });
    },
    /** 設定を解除して、未設定の一覧を返す。解除に失敗したら、そのまま投げる（画面は、設定を残して、理由を出す） */
    clear: async (): Promise<SpecFolderListing> => {
      const repo = getRepo();
      if (!repo) return emptyFolderListing();
      await invoke('clear_spec_folder', { repo });
      return emptyFolderListing();
    },
    /** フォルダの中の 1 ファイルの節。取れなかったときは、投げる（画面が、理由を出す） */
    sections: async (filePath: string): Promise<SectionMeta[]> => {
      const repo = getRepo();
      if (!repo || !filePath) return [];
      return await invoke<SectionMeta[]>('list_spec_folder_sections', { repo, relPath: filePath });
    },
    /** 設計書フォルダの状態と一覧。取れなかったときは、未設定にせず、理由つきで返す */
    list: async (): Promise<SpecFolderListing> => {
      const repo = getRepo();
      if (!repo) return emptyFolderListing();
      try {
        return await invoke<SpecFolderListing>('list_spec_folder', { repo });
      } catch (e) {
        return { ...emptyFolderListing(), error: String(e) };
      }
    },
  };
}
