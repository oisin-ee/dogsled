use api::app::App;
use migration::Migrator;
fn main() -> loco_rs::Result<()> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(loco_rs::cli::main::<App, Migrator>())
}
