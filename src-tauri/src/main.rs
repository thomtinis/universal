#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod automation;
mod batch;
mod clipboard;
mod documents;
mod engines;
mod files;
mod native;
mod network;
mod pictures;
mod privacy;
mod save;
mod screen;
mod store;
mod video;

use automation::Launch;
use std::io::Read;
use tauri::{App, Manager, WebviewWindowBuilder};

fn stop_with_launcher(app: &App) {
    let app = app.handle().clone();
    std::thread::spawn(move || {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        app.exit(1);
    });
}

fn main() {
    let arguments = std::env::args_os()
        .skip(1)
        .map(|part| part.to_string_lossy().into_owned());
    let launch = Launch::read(arguments);
    let hidden = launch.is_hidden();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(launch)
        .manage(automation::Automation::default())
        .manage(batch::Batch::default())
        .manage(clipboard::History::default())
        .manage(files::Work::default())
        .manage(privacy::OpenVault::default())
        .manage(screen::Overlays::default())
        .setup(move |app| {
            if hidden {
                stop_with_launcher(app);
            }
            let window = &app.config().app.windows[0];
            WebviewWindowBuilder::from_config(app.handle(), window)?
                .visible(!hidden)
                .build()?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                screen::closed(window.app_handle(), window.label());
            }
        })
        .invoke_handler(tauri::generate_handler![
            audio::process_audio,
            audio::audio_waveform,
            audio::read_audio_tags,
            audio::write_audio_tags,
            automation::launch_request,
            automation::cli_password,
            automation::cli_path,
            automation::cli_read,
            automation::cli_save,
            automation::cli_finish,
            automation::claim_automation,
            automation::watched_files,
            automation::check_watch,
            automation::take_watched,
            automation::explorer_menu,
            automation::set_explorer_menu,
            automation::set_shortcuts,
            batch::convert_images,
            batch::cancel_batch,
            clipboard::watch_clipboard,
            clipboard::clipboard_entries,
            clipboard::clear_clipboard_entries,
            clipboard::clipboard_to_plain_text,
            engines::list_engines,
            engines::install_engine,
            engines::choose_engine,
            engines::remove_engine,
            files::cancel_work,
            files::move_files,
            files::undo_move,
            files::folder_sizes,
            files::largest_files,
            files::empty_folders,
            files::compare_folders,
            files::sync_folders,
            files::split_file,
            files::join_files,
            files::set_file_times,
            files::list_folder,
            files::wrong_extensions,
            files::list_archive,
            files::test_archive,
            files::extract_archive,
            files::create_archive,
            files::convert_archive,
            native::make_code,
            native::read_codes,
            native::xlsx_to_csv,
            native::rows_to_xlsx,
            native::list_tables,
            native::read_table,
            native::file_hash,
            documents::process_pdf,
            documents::repair_pdf,
            documents::redact_pdf,
            documents::pdf_text,
            documents::pdf_details,
            documents::pdf_page,
            documents::compare_pdfs,
            documents::compare_pdf_page,
            documents::write_pdf,
            documents::read_document,
            native::find_duplicates,
            native::replace_in_files,
            network::network_adapters,
            pictures::open_image,
            pictures::encode_image,
            pictures::save_image,
            pictures::list_fonts,
            pictures::inspect_font,
            pictures::convert_font,
            pictures::find_characters,
            privacy::lock_files,
            privacy::clean_photos,
            privacy::clean_documents,
            privacy::privacy_report,
            privacy::create_keys,
            privacy::sign_files,
            privacy::verify_file,
            privacy::shred_files,
            privacy::vault_state,
            privacy::unlock_vault,
            privacy::lock_vault,
            privacy::add_account,
            privacy::add_account_address,
            privacy::remove_account,
            privacy::vault_codes,
            save::save_file,
            screen::finish_selection,
            screen::close_overlay,
            screen::overlay_settings,
            screen::screen_choices,
            screen::take_screenshot,
            screen::record_screen,
            screen::show_pin,
            screen::show_ruler,
            screen::show_magnifier,
            screen::magnify,
            screen::show_reading_ruler,
            screen::hide_reading_ruler,
            store::store_state,
            store::refresh_catalog,
            store::plan_install,
            store::install_package,
            store::save_package,
            store::install_package_file,
            store::use_package_version,
            store::enable_package,
            store::remove_package,
            store::download_app,
            store::install_app,
            video::process_video,
            video::preview_video,
            video::describe_media
        ])
        .run(tauri::generate_context!())
        .expect("failed to start UNIVERSAL");
}
