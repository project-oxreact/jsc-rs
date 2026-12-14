// Adapted from KIT/probes/app.rs. Preconvert arguments outside each timed batch.
use jsc_rs::application::{Context,Primitive};
fn main() {
    let v: Vec<_> = std::env::args().collect();
    let n:usize = v[2].parse().unwrap();
    let calls:usize = v[3].parse().unwrap();
    let rounds:i32 = v[4].parse().unwrap();
    let mut app=Context::new(&[],&[],|_,_| unreachable!()).unwrap();
    let f=app.evaluate(&v[1].encode_utf16().collect::<Vec<_>>(),10_000_000).unwrap();
    let args = [Primitive::Number(1.),Primitive::Number(2.),Primitive::Number(3.)];
    let args=&args[..n];
    for batch in -3..rounds {
        let mut sum=0.0;
        let start=std::time::Instant::now();
        for _ in 0..calls {
            let val=app.call(&f,args,10_000_000).unwrap();
            sum+=val.value().as_scalar().unwrap().as_number().unwrap();
        }
        let elapsed=start.elapsed().as_nanos();
        println!("{batch}\t{elapsed}\t{sum}\t{}",10_000_000-app.remaining_instructions());
    }
    assert_eq!(app.scalar_tier_stats(),Default::default());
}
