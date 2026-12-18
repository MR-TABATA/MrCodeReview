import { describe, expect, it, vi } from 'vitest';
import { createSpecFolderApi, emptyFolderListing } from './specfolder-api';

const listing = { folder: '/docs', files: ['a.md'], skipped: [], error: null };

describe('設計書フォルダの接続', () => {
  it('without a repo, calls nothing and returns the empty answers', async () => {
    const invoke = vi.fn();
    const api = createSpecFolderApi(invoke, () => null);
    expect(await api.pick()).toBeNull();
    expect(await api.clear()).toEqual(emptyFolderListing());
    expect(await api.sections('a.md')).toEqual([]);
    expect(await api.list()).toEqual(emptyFolderListing());
    expect(invoke).not.toHaveBeenCalled();
  });

  it('picks through the Rust dialog command without sending any path, and passes a cancel (null) through', async () => {
    const invoke = vi.fn().mockResolvedValueOnce(null).mockResolvedValueOnce(listing);
    const api = createSpecFolderApi(invoke, () => '/repo');
    expect(await api.pick()).toBeNull();
    expect(await api.pick()).toEqual(listing);
    expect(invoke).toHaveBeenCalledWith('pick_spec_folder', { repo: '/repo' });
    for (const call of invoke.mock.calls) expect(Object.keys(call[1] as object)).toEqual(['repo']);
  });

  it('lets a failure of clear and of the section list reach the screen, but does not turn a failed listing into "unset"', async () => {
    const invoke = vi.fn().mockRejectedValue('壊れた設定');
    const api = createSpecFolderApi(invoke, () => '/repo');
    await expect(api.clear()).rejects.toBe('壊れた設定');
    await expect(api.sections('a.md')).rejects.toBe('壊れた設定');
    const failed = await api.list();
    expect(failed.error).toBe('壊れた設定');
    expect(failed.folder).toBeNull();
  });

  it('clears with the repo and returns the unset listing', async () => {
    const invoke = vi.fn().mockResolvedValue(undefined);
    const api = createSpecFolderApi(invoke, () => '/repo');
    expect(await api.clear()).toEqual(emptyFolderListing());
    expect(invoke).toHaveBeenCalledWith('clear_spec_folder', { repo: '/repo' });
  });
});
