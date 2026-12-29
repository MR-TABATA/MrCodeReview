import { describe, expect, it } from 'vitest';
import { composeMemo, parseMemo } from './dismissreason';

describe('「無視」の理由と、対応メモ', () => {
  it('理由とひとことを「理由: ひとこと」にする。ひとことが無ければ、理由の語だけ', () => {
    expect(composeMemo('intended', '  おすすめ欄だけ ', 'ja')).toBe('意図どおり: おすすめ欄だけ');
    expect(composeMemo('minor', '', 'ja')).toBe('軽微');
    expect(composeMemo('false', 'covered', 'en')).toBe('False positive: covered');
    expect(composeMemo(null, '前のメモ', 'ja')).toBe('前のメモ');
  });

  it('日本語と英語の、どちらで保存したメモも読める（全角のコロンも）', () => {
    expect(parseMemo('意図どおり: a')).toEqual({ reason: 'intended', text: 'a' });
    expect(parseMemo('Intended: a')).toEqual({ reason: 'intended', text: 'a' });
    expect(parseMemo('誤検知：b')).toEqual({ reason: 'false', text: 'b' });
    expect(parseMemo('Minor')).toEqual({ reason: 'minor', text: '' });
  });

  it('理由の語で始まるだけの文は、理由にしない', () => {
    expect(parseMemo('誤検知でした')).toEqual({ reason: null, text: '誤検知でした' });
    expect(parseMemo('軽微な直しをした')).toEqual({ reason: null, text: '軽微な直しをした' });
    expect(parseMemo('')).toEqual({ reason: null, text: '' });
  });

  it('言語を切り替えて選び直しても、理由は二重に付かない', () => {
    expect(composeMemo('minor', parseMemo('意図どおり: a').text, 'en')).toBe('Minor: a');
  });
});
