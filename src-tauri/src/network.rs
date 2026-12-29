use crate::audio::guarded;
use crate::files::Work;
use tauri::State;
use universal_core::network;

#[tauri::command(async)]
pub fn network_adapters(work: State<Work>) -> Result<String, String> {
    let cancel = work.begin();
    guarded(|| network::adapters(&cancel))
}
