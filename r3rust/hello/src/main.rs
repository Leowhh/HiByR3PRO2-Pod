fn main() {
    println!(
        "hello from rust: arch={} os={}",
        std::env::consts::ARCH,
        std::env::consts::OS
    );
    let x: f64 = 2.0;
    println!("sqrt2={:.6}", x.sqrt());
    println!("args={:?}", std::env::args().collect::<Vec<_>>());
}
