import { repoRelative } from './specfolder-api';
import { describe, expect, it, vi } from 'vitest';
import { createSpecFolderApi, emptyFolderList, MAX_SPEC_FOLDERS } from './specfolder-api';

describe('設計書フォルダの接続', () => {
  it('allows 3 folders (the same number as the backend)', () => {
    expect(MAX_SPEC_FOLDERS).toBe(3);
  });

  it('lists the registered folders, and treats an empty answer as "none"', async () => {
    const invoke = vi.fn().mockResolvedValueOnce([{ folder: '/docs', error: null }]).mockResolvedValueOnce(null);
    const api = createSpecFolderApi(invoke);
    expect(await api.list()).toEqual({ folders: [{ folder: '/docs', error: null }], error: null });
    expect(await api.list()).toEqual(emptyFolderList());
    expect(invoke).toHaveBeenCalledWith('list_spec_folders');
  });

  it('does not turn a failed read into "no folders": it returns the reason', async () => {
    const api = createSpecFolderApi(vi.fn().mockRejectedValue('壊れた設定'));
    expect(await api.list()).toEqual({ folders: [], error: '壊れた設定' });
  });

  it('registers a folder and picks files through the Rust dialogs without sending any path to register, and passes a cancel (null) through', async () => {
    const invoke = vi.fn().mockResolvedValueOnce(null).mockResolvedValueOnce([{ folder: '/docs', error: null }]).mockResolvedValueOnce(null).mockResolvedValueOnce(['/docs/a.md', '/docs/sub/b.md']);
    const api = createSpecFolderApi(invoke);
    expect(await api.add()).toBeNull();
    expect(await api.add()).toEqual([{ folder: '/docs', error: null }]);
    expect(await api.pickFiles('/docs')).toBeNull();
    expect(await api.pickFiles('/docs')).toEqual(['/docs/a.md', '/docs/sub/b.md']);
    expect(invoke.mock.calls.map((c) => c[0])).toEqual(['add_spec_folder', 'add_spec_folder', 'pick_spec_folder_files', 'pick_spec_folder_files']);
    expect(invoke.mock.calls[0]).toHaveLength(1); // 登録するフォルダは、画面からは渡さない
    expect(invoke.mock.calls[2][1]).toEqual({ folder: '/docs' });
  });

  it('lets a failure of add, remove, pick and the section list reach the screen', async () => {
    const api = createSpecFolderApi(vi.fn().mockRejectedValue('設計書フォルダは、3 個まで登録できます'));
    await expect(api.add()).rejects.toBe('設計書フォルダは、3 個まで登録できます');
    await expect(api.remove('/docs')).rejects.toBe('設計書フォルダは、3 個まで登録できます');
    await expect(api.pickFiles('/docs')).rejects.toBe('設計書フォルダは、3 個まで登録できます');
    await expect(api.sections('/docs/a.md')).rejects.toBe('設計書フォルダは、3 個まで登録できます');
  });

  it('removes by folder and returns the list after it; asks for sections only with a path', async () => {
    const invoke = vi.fn().mockResolvedValue([]);
    const api = createSpecFolderApi(invoke);
    expect(await api.remove('/docs')).toEqual([]);
    expect(invoke).toHaveBeenCalledWith('remove_spec_folder', { folder: '/docs' });
    invoke.mockClear();
    expect(await api.sections('')).toEqual([]);
    expect(invoke).not.toHaveBeenCalled();
    await api.sections('/docs/a.md');
    expect(invoke).toHaveBeenCalledWith('list_spec_folder_sections', { path: '/docs/a.md' });
  });
});

describe('repoRelative', () => {
  it('makes only paths inside the repository relative', () => {
    expect(repoRelative('/a/repo/', '/a/repo/x.md')).toBe('x.md');
    expect(repoRelative('/a/repo', '/a/repo/docs/x.md')).toBe('docs/x.md');
    expect(repoRelative('/a/repo/', '/a/repo-docs/x.md')).toBe('/a/repo-docs/x.md');
    expect(repoRelative('', '/a/x.md')).toBe('/a/x.md');
  });
});
