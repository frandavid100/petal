use deckcraft_engine as e;
fn main(){ let a:Vec<String>=std::env::args().collect(); let b=std::fs::read(&a[1]).unwrap(); let d=std::sync::Arc::new(e::cmd::file::loaded_file("a.pptx",&b).unwrap().doc);
 for (i,w) in [960.0,960.0].iter().enumerate(){ let scale=w/d.slide_size.width; let t=std::time::Instant::now(); let r=deckcraft_render::render_slide(&d,0,&deckcraft_render::RenderOpts{scale,..Default::default()}); println!("{:?}",t.elapsed()); std::fs::write(format!("{}-{i}.png",a[2]),r.to_png()).unwrap(); }
 println!("{}",std::fs::read_to_string("/proc/self/status").unwrap_or_default().lines().filter(|l|l.starts_with("VmRSS")||l.starts_with("RssAnon")).collect::<Vec<_>>().join(" ")); 
 if a.len()>3 { let o=deckcraft_pdf::PdfOptions::default(); std::fs::write(&a[3],deckcraft_pdf::export(&d,&o).unwrap()).unwrap(); } }
