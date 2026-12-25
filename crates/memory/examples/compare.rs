//! Compares the memory of each process with what `top` says at the same moment.

fn main() {
    let ours = memory::processes();
    let top = memory::footprints_of_all();
    let mut rows: Vec<(u64, u64, i32, String)> = ours
        .iter()
        .filter_map(|p| {
            let name = p.path.file_name()?.to_string_lossy().into_owned();
            Some((p.footprint?, *top.get(&p.pid)?, p.pid, name))
        })
        .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.0));
    let (a, b) = rows.iter().fold((0, 0), |(a, b), r| (a + r.0, b + r.1));
    println!("{} processes: ours {} MB, top {} MB", rows.len(), a >> 20, b >> 20);
    for (ours, top, pid, name) in rows.iter().take(8) {
        println!("{:>6} MB {:>6} MB  {pid} {name}", ours >> 20, top >> 20);
    }
}
