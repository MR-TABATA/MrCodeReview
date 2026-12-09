// 「観点内容」: 各観点が何を見るかを、観点の本文から取り出す。手書きの説明は持たない（観点を足しても、説明が古くならない）。

import { CODE_IDS, CONVENTIONS_ID, DOC_IDS, TARGETED_SECURITY_IDS, TERRAFORM_IDS } from './recipescope';
import type { Recipe } from './types';

/** 「守ること」の節の見出し。ここから先（重大度の基準・出力の規則）は、出さない。日本語・英語の組み込みと、書式をまねた自作の観点。 */
const RULES_HEADING = /^(守ること|Rules|Strict Rules)\s*[:：]?\s*$/i;
/** 取り出した先頭にある、見出しだけの行（「見る観点:」など）。見出しは画面側で付けるので、落とす。 */
const LEAD_HEADING = /^(見る観点|見るもの|Review angles|Focus Areas|What to look for)\s*[:：]\s*$/i;

export type GuideBlock = { kind: 'p'; text: string } | { kind: 'li'; text: string; depth: number } | { kind: 'h'; text: string };

/**
 * 観点の本文から、「何を見るか」を取り出す。
 * 先頭の `# 見出し` と、役割の文（最初の段落）のあと、「守ること」の節の前まで。HTML コメント（`<!-- spec -->` など）は除く。
 * 取り出せなかったとき（書式が違う自作の観点）は null。呼び出し側が、本文の最初の 1 行に落とす。
 */
export function guideBlocks(prompt: string): GuideBlock[] | null {
  const lines = prompt.replace(/\r\n?/g, '\n').split('\n');
  let i = 0;
  while (i < lines.length && lines[i].trim() === '') i++;
  if (i < lines.length && /^#\s/.test(lines[i])) i++;
  // 役割の文の前の、空行と HTML コメント（`<!-- related -->` など）を飛ばす
  while (i < lines.length && (lines[i].trim() === '' || /^<!--.*-->$/.test(lines[i].trim()))) i++;
  // 役割の文（最初の段落）を飛ばす。ただし、最初の行が箇条書き・見出しなら、それは役割の文ではない
  if (i < lines.length && !/^\s*[-*]\s/.test(lines[i]) && !LEAD_HEADING.test(lines[i].trim())) {
    while (i < lines.length && lines[i].trim() !== '') i++;
  }
  const out: GuideBlock[] = [];
  for (; i < lines.length; i++) {
    const raw = lines[i];
    const t = raw.trim();
    if (RULES_HEADING.test(t)) break;
    if (t === '' || /^<!--.*-->$/.test(t)) continue;
    if (out.length === 0 && LEAD_HEADING.test(t)) continue;
    const li = /^(\s*)[-*]\s+(.*)$/.exec(raw);
    if (li) {
      out.push({ kind: 'li', text: li[2].trim(), depth: Math.min(2, Math.floor(li[1].length / 2)) });
    } else if (/^\*\*[^*]+\*\*$/.test(t)) {
      // 太字だけの行は、小見出し（doc-* の「**あなたの守備範囲（これだけを見る）**」）
      out.push({ kind: 'h', text: t.slice(2, -2) });
    } else if (/[:：]$/.test(t) && t.length <= 40) {
      out.push({ kind: 'h', text: t.replace(/[:：]$/, '') });
    } else {
      out.push({ kind: 'p', text: t });
    }
  }
  return out.length > 0 ? out : null;
}

/** 取り出せなかったときの、本文の最初の 1 行（見出し・コメント・空行は除く）。 */
export function firstLineOf(prompt: string): string {
  const line = prompt
    .split('\n')
    .map((l) => l.trim())
    .find((l) => l && !l.startsWith('#') && !l.startsWith('<!--'));
  return line ?? '';
}

export type GuideGroupKey = 'code' | 'targeted' | 'reference' | 'tf' | 'doc' | 'repo';

const REFERENCE_IDS: readonly string[] = ['spec', CONVENTIONS_ID];


/** どの塊か。README の分け方と同じ。組み込みでない観点（このリポジトリの観点）は repo。 */
export function guideGroupOf(r: Recipe): GuideGroupKey {
  if (TARGETED_SECURITY_IDS.includes(r.id)) return 'targeted';
  if (TERRAFORM_IDS.includes(r.id)) return 'tf';
  if (DOC_IDS.includes(r.id)) return 'doc';
  if (REFERENCE_IDS.includes(r.id)) return 'reference';
  if (CODE_IDS.includes(r.id)) return 'code';
  return 'repo';
}

const ORDER: GuideGroupKey[] = ['code', 'targeted', 'reference', 'tf', 'doc', 'repo'];


// ── README の表をそのまま出す ───────────────────────────────────────────────

export interface ReadmeRow {
  id: string;
  /** ID のあとに付く注記（「（実験的）」「(Experimental)」）。無ければ空 */
  suffix: string;
  /** 「見るもの」の列（README の文。`code` と **太字** を含む） */
  text: string;
}

export interface ReadmeSection {
  heading: string;
  /** 見出しと表のあいだの文（最初の段落） */
  intro: string;
  rows: ReadmeRow[];
}

/**
 * README の「### 見出し」ごとに、表（`| \`id\` | 説明 |`）の行を、書いてある順に取り出す。表の無い節は除く。
 * 画面は、README を正として、これをそのまま出す（手書きの説明を、別に持たない）。
 */
export function parseReadmeSections(md: string): ReadmeSection[] {
  const out: ReadmeSection[] = [];
  let cur: ReadmeSection | null = null;
  let introOpen = false;
  for (const line of md.replace(/\r\n?/g, '\n').split('\n')) {
    if (/^#{1,3}\s/.test(line)) {
      cur = /^###\s/.test(line) ? { heading: line.replace(/^###\s+/, '').trim(), intro: '', rows: [] } : null;
      if (cur) out.push(cur);
      introOpen = cur !== null;
      continue;
    }
    if (!cur) continue;
    const row = /^\|\s*`([a-z][a-z0-9-]*)`([^|]*)\|\s*(.*?)\s*\|\s*$/.exec(line);
    if (row) {
      cur.rows.push({ id: row[1], suffix: row[2].trim(), text: row[3] });
      introOpen = false;
      continue;
    }
    if (line.startsWith('|')) {
      introOpen = false;
      continue;
    }
    if (introOpen && cur.rows.length === 0 && line.trim() !== '' && cur.intro === '') cur.intro = line.trim();
  }
  return out.filter((s) => s.rows.length > 0);
}

export interface GuideRow {
  id: string;
  suffix: string;
  /** 「見るもの」。README の文。README に無い観点は、本文の最初の 1 行 */
  text: string;
  /** README に載っているか */
  fromReadme: boolean;
  /** この画面の観点（本文の「詳しく」・タイトル・自作かの判定に使う）。README にあって、いまの一覧に無ければ null */
  recipe: Recipe | null;
}

export interface GuideSection {
  key: GuideGroupKey;
  /** README の見出し（README に無い塊は null。呼び出し側が、既定の見出しを使う） */
  heading: string | null;
  intro: string;
  rows: GuideRow[];
}

/**
 * ページの内容。塊と行の順・見出し・説明文・表は、README のまま。
 * README に無い観点（このリポジトリの観点・README に足し忘れた観点）は、その塊の末尾（どの塊にも入らなければ「このリポジトリの観点」）に、本文の最初の 1 行で足す。
 */
export function guideModel(recipes: readonly Recipe[], readmeMd: string): GuideSection[] {
  const byId = new Map(recipes.map((r) => [r.id, r]));
  const used = new Set<string>();
  const sections: GuideSection[] = [];
  for (const sec of parseReadmeSections(readmeMd)) {
    const key = guideGroupOf({ id: sec.rows[0].id } as Recipe);
    if (key === 'repo') continue; // README の、観点の表ではない表（観点の ID でないもの）
    sections.push({
      key,
      heading: sec.heading,
      intro: sec.intro,
      rows: sec.rows.map((row) => {
        used.add(row.id);
        return { id: row.id, suffix: row.suffix, text: row.text, fromReadme: true, recipe: byId.get(row.id) ?? null };
      }),
    });
  }
  const extra = (r: Recipe): GuideRow => ({ id: r.id, suffix: '', text: firstLineOf(r.prompt), fromReadme: false, recipe: r });
  for (const r of recipes) {
    if (used.has(r.id)) continue;
    const key = guideGroupOf(r);
    let sec = sections.find((s) => s.key === key);
    if (!sec) {
      sec = { key, heading: null, intro: '', rows: [] };
      sections.push(sec);
    }
    sec.rows.push(extra(r));
  }
  return ORDER.flatMap((key) => sections.filter((s) => s.key === key));
}
