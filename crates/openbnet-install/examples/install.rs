// SPDX-License-Identifier: GPL-3.0-or-later
//! Installs or updates a product without the launcher:
//!
//! `cargo run --release -p openbnet-install --example install -- <product> <folder> [seconds]`
//!
//! Pauses after `seconds`, if given. Run it again to continue.

use std::sync::Arc;
use std::time::{Duration, Instant};

use openbnet_core::ribbit::Region;
use openbnet_core::transport::HttpTransport;
use openbnet_install::{Job, Order};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [product, root, rest @ ..] = args.as_slice() else {
        eprintln!("usage: install <product> <folder> [seconds]");
        return;
    };
    let limit = rest.first().and_then(|text| text.parse().ok()).map(Duration::from_secs);
    let order = Order {
        product: product.clone(),
        region: Region::Us,
        root: root.into(),
        locale: "enUS".to_owned(),
        languages: None,
        packs: None,
    };
    let start = Instant::now();
    let job = Job::start(order, Arc::new(HttpTransport::new()));
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let look = job.progress();
        println!(
            "{:>4} s {:?} {:.1} % {} / {} MB, {} MB/s, {:?} s left",
            start.elapsed().as_secs(),
            look.state,
            look.fraction() * 100.0,
            look.downloaded / 1_000_000,
            look.download_total / 1_000_000,
            look.download_rate / 1_000_000,
            look.seconds_left,
        );
        if look.state.is_over() {
            break;
        }
        if limit.is_some_and(|limit| start.elapsed() > limit) {
            job.pause();
        }
    }
}
