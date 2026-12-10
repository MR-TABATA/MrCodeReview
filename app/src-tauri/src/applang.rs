//! アプリが、いま使っている表示言語を、状態として持つ。
//!
//! 画面へ返すエラーなど、「文にする所」が、ここを読む。コマンドごとに `lang` を受け取る形にはしない（設計書 ja-literals の決定）。
//!
//! 更新するのは、次の 2 か所だけ:
//! - 起動時（設定の言語を解決した直後。`auto` は OS の言語）
//! - 画面で言語を変えたとき（`set_menu_language`）
//!
//! CLI（`mrcr`・別プロセス）は、これを使わない。`--lang`・設定から、自分で言語を決める。

use crate::i18n::{Lang, SUPPORTED};
use std::sync::atomic::{AtomicUsize, Ordering};

/// `SUPPORTED` の添字。0 は、既定の言語（`ja`）。
static CURRENT: AtomicUsize = AtomicUsize::new(0);

fn index_of(lang: Lang) -> usize {
    SUPPORTED.iter().position(|(_, l)| *l == lang).unwrap_or(0)
}

fn lang_at(index: usize) -> Lang {
    SUPPORTED.get(index).map(|(_, l)| *l).unwrap_or_default()
}

pub fn set(lang: Lang) {
    CURRENT.store(index_of(lang), Ordering::Relaxed);
}

pub fn get() -> Lang {
    lang_at(CURRENT.load(Ordering::Relaxed))
}

/// スナップショットの失敗を、アプリのいまの表示言語で文にする（画面へ返す境目で使う）。
/// 枠の文に入れて文にする（枠も、いまの表示言語で組み立てる）。
pub fn snapshot_framed(e: mrcr_core::snapshot::SnapshotError, frame: mrcr_core::snapshot::Frame) -> String {
    e.framed(get(), frame)
}

/// 履歴（`store.rs`）の失敗を、アプリのいまの表示言語で文にする（画面へ返す境目で使う）。
pub fn store_error(e: mrcr_core::store::StoreError) -> String {
    e.message(get())
}

/// フックの設定・インストールの失敗を、アプリのいまの表示言語で文にする。
pub fn hook_error(e: mrcr_core::hooks::HookError) -> String {
    e.message(get())
}

/// 信頼の記録の失敗を、アプリのいまの表示言語で文にする。
pub fn trust_error(e: mrcr_core::trust::TrustError) -> String {
    e.message(get())
}

/// 基準の文書の失敗を、アプリのいまの表示言語で文にする。
pub fn spec_error(e: mrcr_core::spec::SpecError) -> String {
    e.message(get())
}

/// API キーの保管の失敗を、アプリのいまの表示言語で文にする。
pub fn keychain_error(e: crate::keychain::KeychainError) -> String {
    e.message(get())
}

/// 履歴の集計・削除の失敗を、アプリのいまの表示言語で文にする。
pub fn repodata_error(e: crate::repodata::RepoDataError) -> String {
    e.message(get())
}

/// LLM 設定の失敗を、アプリのいまの表示言語で文にする。
pub fn byok_error(e: mrcr_core::byok::ByokError) -> String {
    e.message(get())
}

/// メモ・対応済みの印の失敗を、アプリのいまの表示言語で文にする。
pub fn notes_error(e: mrcr_core::notes::NotesError) -> String {
    e.message(get())
}

/// エージェントの報告の失敗を、アプリのいまの表示言語で文にする。
pub fn agent_report_error(e: mrcr_core::agent_report::AgentReportError) -> String {
    e.message(get())
}

pub fn snapshot_error(e: mrcr_core::snapshot::SnapshotError) -> String {
    e.message(get())
}

#[cfg(test)]
mod tests {
    use super::*;

    // 注意: 並行で走る他のテストが、`get()` の値に頼ることがある。ここでは、グローバルの値を書き換えない。

    #[test]
    fn every_supported_language_round_trips_through_its_index() {
        for (_, lang) in SUPPORTED {
            assert_eq!(lang_at(index_of(*lang)), *lang);
        }
    }

    #[test]
    fn the_initial_state_is_the_default_language_and_an_unknown_index_falls_back_to_it() {
        assert_eq!(lang_at(0), Lang::default());
        assert_eq!(lang_at(usize::MAX), Lang::default());
    }

    #[test]
    fn the_default_language_is_the_first_supported_one() {
        assert_eq!(SUPPORTED[0].1, Lang::default());
    }
}
