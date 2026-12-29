// 「無視」の理由。保存先は対応メモで、形は「理由: ひとこと」（ひとことが無ければ、理由の語だけ）。DB の形は変えない。
// メモは、保存したときの言語の語になる。言語を切り替えても理由が二重に付かないように、読むときは対応するすべての言語の語を見る。

import { msg, type Lang } from './i18n';
import { SUPPORTED_LANGS } from './locales';

export const DISMISS_REASONS = ['false', 'intended', 'minor'] as const;
export type DismissReason = (typeof DISMISS_REASONS)[number];

export function reasonLabel(reason: DismissReason, lang: Lang): string {
  const m = msg(lang).mainUi;
  return { false: m.falsePositiveMemo, intended: m.intendedMemo, minor: m.minorMemo }[reason];
}

/** メモを、先頭の理由の語と、残りの文に分ける。理由の語で始まらないメモは、そのまま文として返す。 */
export function parseMemo(memo: string): { reason: DismissReason | null; text: string } {
  const s = memo.trim();
  for (const reason of DISMISS_REASONS) {
    for (const { code: lang } of SUPPORTED_LANGS) {
      const label = reasonLabel(reason, lang);
      if (s === label) return { reason, text: '' };
      const rest = s.slice(label.length);
      if (s.startsWith(label) && /^[:：]/.test(rest)) return { reason, text: rest.slice(1).trim() };
    }
  }
  return { reason: null, text: s };
}

export function composeMemo(reason: DismissReason | null, text: string, lang: Lang): string {
  const t = text.trim();
  if (!reason) return t;
  return t ? `${reasonLabel(reason, lang)}: ${t}` : reasonLabel(reason, lang);
}
