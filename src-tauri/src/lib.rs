//! BE-Mail - Rust core.
//! The core acts as the "trusted backend": every Graph call and every token lives
//! here, never in the webview.

mod ai;
mod auth;
mod backend;
mod cache;
mod caldav;
mod claude;
mod commands;
mod config;
mod download;
mod graph;
mod imap;
mod mcp;
mod models;
mod net;
mod notifier;
mod todo;
mod token_store;

/// `be-mail.exe mcp`: the MCP server an AI client starts. No window and no
/// tokens; it passes every call on to the running app.
pub fn run_mcp_bridge() {
    mcp::bridge::run();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        // Auto-updater + restart after installing. Endpoints and the public key
        // live in tauri.conf.json; the frontend drives the check and download.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            // Install the rustls crypto provider (ring) explicitly as the process
            // default. Otherwise the separate rustls users (IMAP + reqwest) share no
            // provider and panic at runtime with "no process default CryptoProvider".
            let _ = rustls::crypto::ring::default_provider().install_default();
            // Background poller for new-mail notifications.
            notifier::start(app.handle().clone());
            // AI worker: triage and drafts for new mail (only when switched on).
            ai::pipeline::start(app.handle().clone());
            // Answers AI clients (MCP), when that is switched on in Settings > AI.
            #[cfg(windows)]
            mcp::server::start();
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::save_config,
            commands::set_notifications_enabled,
            commands::bewaar_json,
            commands::kies_json,
            commands::auth_status,
            commands::login,
            commands::logout,
            commands::list_accounts,
            commands::set_active_account,
            commands::add_imap_account,
            commands::test_imap_connection,
            commands::imap_presets_for,
            commands::list_all_folders,
            commands::get_account,
            commands::list_folders,
            commands::create_folder,
            commands::rename_folder,
            commands::delete_folder,
            commands::move_folder,
            commands::list_messages,
            commands::get_message,
            commands::set_read,
            commands::set_flag,
            commands::delete_message,
            commands::move_message,
            commands::send_message,
            commands::search_messages,
            commands::get_conversation,
            commands::company_mail,
            commands::claude_key_status,
            commands::set_claude_key,
            ai::ai_get_settings,
            ai::ai_save_settings,
            ai::ai_set_lang,
            ai::ai_overview,
            ai::ai_message_info,
            ai::ai_statuses,
            ai::ai_analyze,
            ai::ai_draft,
            ai::ai_set_draft_state,
            ai::ai_style,
            ai::ai_save_style_notes,
            ai::ai_sync_sent,
            ai::ai_clear_data,
            mcp::mcp_info,
            mcp::mcp_save_settings,
            mcp::mcp_set_compose_style,
            mcp::gitworkflow_save_settings,
            mcp::gitworkflow::gitworkflow_send,
            commands::create_draft,
            commands::update_draft,
            commands::send_draft,
            commands::list_attachments,
            commands::inline_images,
            commands::sender_photo,
            commands::fetch_remote_image,
            commands::wake_snoozed,
            commands::download_attachment,
            commands::download_message,
            commands::search_advanced,
            commands::move_message_returning,
            commands::list_rules,
            commands::set_rule_enabled,
            commands::delete_rule,
            commands::get_auto_reply,
            commands::set_auto_reply,
            commands::list_categories,
            commands::set_message_categories,
            commands::rsvp_message,
            commands::invite_details,
            commands::block_sender,
            commands::list_events,
            commands::create_event,
            commands::update_event,
            commands::update_event_times,
            commands::search_people,
            commands::delete_event,
            todo::todo_load,
            todo::todo_save_project,
            todo::todo_delete_project,
            todo::todo_save_column,
            todo::todo_delete_column,
            todo::todo_reorder,
            todo::todo_save_task,
            todo::todo_delete_task,
            todo::todo_delete_tasks,
            todo::todo_archive_task,
            todo::todo_add_attachment,
            todo::todo_attachment_data,
            todo::todo_open_attachment,
            todo::todo_save_attachment,
            todo::todo_delete_attachment,
        ])
        .run(tauri::generate_context!())
        .expect("Fout bij het starten van BE-Mail");
}
