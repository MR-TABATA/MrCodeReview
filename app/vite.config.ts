import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { defineConfig, type Plugin } from 'vite';

/**
 * 観点内容のページは、README の観点の表を、そのまま出す。README を、文字列として渡す（`virtual:mrcr-readme`）。
 * 仮想モジュールなので、開発サーバーの読み取り範囲（`server.fs`）は広げない。README を直すと、画面も更新される。
 */
function readmeModule(): Plugin {
  const id = 'virtual:mrcr-readme';
  const ja = fileURLToPath(new URL('../README.ja.md', import.meta.url));
  const en = fileURLToPath(new URL('../README.md', import.meta.url));
  return {
    name: 'mrcr-readme',
    resolveId: (source) => (source === id ? `\0${id}` : null),
    load(source) {
      if (source !== `\0${id}`) return null;
      this.addWatchFile(ja);
      this.addWatchFile(en);
      return `export const readmeJa = ${JSON.stringify(readFileSync(ja, 'utf8'))};\nexport const readmeEn = ${JSON.stringify(readFileSync(en, 'utf8'))};\n`;
    },
  };
}

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;
// @ts-expect-error process is a nodejs global
const inTest = Boolean(process.env.VITEST);

export default defineConfig({
  plugins: [readmeModule()],
  clearScreen: false,
  server: {
    port: 1430,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: 'ws', host, port: 1431 } : undefined,
    watch: { ignored: ['**/src-tauri/**', '**/.dev/**'] },
    // テストだけ、同じリポジトリの mrcr-core のソース（識別子の書式の突き合わせ。findingtag.test.ts）を読めるようにする。開発サーバーの読み取り範囲は広げない
    fs: inTest ? { allow: ['.', '../crates/mrcr-core/src'] } : undefined,
  },
});
