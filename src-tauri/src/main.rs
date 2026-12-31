// В готовой сборке не открывать чёрное окно консоли рядом с приложением.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod covers;
mod editor;
mod edits;
mod jobs;
mod logging;
mod models;
mod places;
mod recommendations;
mod reports;
mod setup;
mod sharing;
mod start;
mod state;
mod statistics;
mod updates;

use std::path::PathBuf;

use tauri::Manager;

/// Другая папка данных: для разработки и проверок, чтобы не трогать настоящие.
const DATA_DIR_VARIABLE: &str = "UGT_DATA_DIR";

/// Вопрос от удаления программы, а не запуск: стоят ли сейчас переводы в играх.
/// Дальше идёт папка данных, ответ это код выхода.
const TRANSLATIONS_QUESTION: &str = "--has-translated-games";

fn show_window(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let shown = window
        .unminimize()
        .and_then(|()| window.show())
        .and_then(|()| window.set_focus());
    if let Err(error) = shown {
        tracing::warn!(%error, "окно не показалось");
    }
}

fn main() {
    let mut arguments = std::env::args_os().skip(1);
    if arguments
        .next()
        .is_some_and(|name| name == TRANSLATIONS_QUESTION)
    {
        let data_dir = PathBuf::from(arguments.next().unwrap_or_default());
        std::process::exit(setup::has_translated_games(&data_dir).into());
    }
    // Второе окно мешало бы первому: они меняли бы одни и те же игры. После
    // обновления прежняя программа ещё закрывается, и ждать нужно её.
    if std::env::args_os().any(|name| name == updates::AFTER_UPDATE) {
        updates::wait_for_old_version();
    } else if ugt_plugin_bridge::show_running(ugt_plugin_bridge::port()) {
        return;
    }
    updates::finish();
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = match std::env::var_os(DATA_DIR_VARIABLE) {
                Some(path) => PathBuf::from(path),
                None => app.path().app_local_data_dir()?,
            };
            start::begin(app.handle(), data_dir);
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol(covers::SCHEME, |context, request, responder| {
            let app = context.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(covers::answer(
                    app.try_state().as_deref(),
                    request.uri().path(),
                ));
            });
        })
        .invoke_handler(tauri::generate_handler![
            commands::cancel_localization,
            commands::finish_early,
            setup::cancel_model_download,
            commands::choose_hero,
            setup::choose_model,
            setup::download_models,
            setup::open_driver_page,
            start::wait_for_start,
            commands::get_app_status,
            commands::get_database_damage,
            commands::get_game_details,
            commands::get_game_fonts,
            commands::get_game_update,
            commands::get_updated_games,
            commands::get_games,
            commands::get_job_progress,
            setup::get_model_status,
            setup::get_models,
            commands::get_plugin_plan,
            commands::launch_game,
            commands::open_logs_folder,
            commands::pick_game_exe,
            commands::pick_game_folder,
            setup::remove_model,
            commands::start_localization,
            commands::uninstall_translation,
            covers::choose_cover,
            covers::get_steam_games,
            covers::reset_cover,
            editor::get_strings,
            editor::check_strings,
            editor::save_string,
            editor::review_strings,
            editor::retranslate_strings,
            editor::undo_edit,
            editor::get_similar,
            editor::get_glossary,
            editor::save_term,
            editor::delete_term,
            editor::save_character,
            editor::delete_character,
            editor::get_length_limits,
            editor::save_length_limits,
            editor::search_memory,
            edits::edit_memory,
            edits::install_edits,
            edits::get_waiting_edits,
            edits::get_memory_games,
            edits::count_memory,
            edits::clear_memory,
            editor::delete_memory,
            editor::export_memory,
            editor::import_memory,
            sharing::export_translation,
            sharing::find_or_add_game,
            sharing::forget_translation,
            sharing::import_translation,
            sharing::publish_translation,
            recommendations::get_recommendations,
            sharing::search_catalog,
            sharing::take_translation,
            sharing::unpublish_translation,
            sharing::rate_translation,
            sharing::get_catalog_entry,
            updates::get_update,
            updates::install_update,
            updates::postpone_update,
            reports::get_report_facts,
            reports::pick_report_picture,
            reports::paste_report_picture,
            reports::drop_report_pictures,
            reports::send_report,
            reports::get_inbox,
            reports::close_report,
            reports::get_answers,
            reports::mark_answer_seen,
            reports::answer_report,
            reports::hide_translation,
            statistics::get_statistics,
            statistics::get_statistics_feed,
        ])
        .run(tauri::generate_context!());

    if let Err(error) = result {
        tracing::error!(%error, "приложение остановлено из-за ошибки");
        eprintln!("LDRUGT не запустился: {error}");
        std::process::exit(1);
    }
}
