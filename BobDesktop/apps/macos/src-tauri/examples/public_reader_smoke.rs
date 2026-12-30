#[path="../src/services/public_page_reader.rs"]
mod public_page_reader;
fn main() {
    let urls=std::env::args().skip(1).collect::<Vec<_>>();
    let mut context=tauri::generate_context!();
    context.config_mut().app.windows.clear();
    context.config_mut().identifier="com.bobwork.public-reader-smoke".into();
    tauri::Builder::default().setup(move |app| {
        let app=app.handle().clone();
        tauri::async_runtime::spawn(async move {
            for url in urls {
                let result=public_page_reader::read(&app,&url).await;
                println!("{}",serde_json::json!({"url":url,"result":result}));
            }
            app.exit(0);
        });
        Ok(())
    }).run(context).expect("reader smoke runtime");
}
