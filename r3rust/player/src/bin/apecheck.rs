use std::{fs::File, io::BufReader, time::Instant};
fn main() {
    let mut count = 0;
    let mut failed = 0;
    for path in std::env::args().skip(1) {
        let mut d = match ape_decoder::ApeDecoder::new(BufReader::new(File::open(path).unwrap())) {
            Ok(a) => a,
            Err(e) => {
                failed += 1;
                eprintln!("header {e}");
                continue;
            }
        };
        let i = d.info();
        let total = i.total_frames;
        print!(
            "ver={} level={} {} Hz {}b {}ch frames={} samples={} ",
            i.version,
            i.compression_level,
            i.sample_rate,
            i.bits_per_sample,
            i.channels,
            total,
            i.blocks_per_frame
        );
        for n in [0, total / 2, total - 1] {
            let start = Instant::now();
            let mut pcm = Vec::new();
            let result = (|| -> ape_decoder::ApeResult<usize> {
                let mut frame = d.begin_blocks(n)?;
                let mut size = 0;
                while d.next_blocks(&mut frame, &mut pcm, 1024)? > 0 {
                    size += pcm.len()
                }
                Ok(size)
            })();
            match result {
                Ok(size) => print!("{}ms/{}B ", start.elapsed().as_millis(), size),
                Err(e) => {
                    failed += 1;
                    print!("frame={n} error {e} ");
                    break;
                }
            }
        }
        println!();
        count += 1;
    }
    println!("files={count} errors={failed}");
    if count == 0 || failed > 0 {
        std::process::exit(1)
    }
}
