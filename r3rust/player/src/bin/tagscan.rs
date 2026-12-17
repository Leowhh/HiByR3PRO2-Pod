// Optional prewarm on an idle player. Does not open audio, modify the library or write to the card.
#[path="../gbk.rs"] mod gbk;
#[path="../text_codec.rs"] mod text_codec;
#[path="../metadata.rs"] mod metadata;
use std::io::BufRead;
fn main()->std::io::Result<()>{
    unsafe {libc::nice(17);}
    let out=std::env::args().nth(1).expect("output cache");
    let mut cache=metadata::Cache::new();
    let file=std::fs::File::open("/usr/data/r3dev/library.txt")?;
    for row in std::io::BufReader::new(file).lines().skip(1){
        let row=row?;let path=row.split('\t').next().unwrap_or("");
        if metadata::companion(std::path::Path::new(path)){continue}
        let key=metadata::hash(path);
        if cache.contains_key(&key){continue}
        if let Ok(meta)=std::fs::metadata(path){
            if let Some(t)=metadata::read(path){
                cache.insert(key,(metadata::stamp(&meta),t));
                if cache.len()%500==0 {eprintln!("scanned {}",cache.len());}
            }
        }
    }
    eprintln!("files={} albums={}",cache.len(),cache.values().filter(|v|!v.1.album.is_empty()).count());
    metadata::save(&out,&cache)
}
