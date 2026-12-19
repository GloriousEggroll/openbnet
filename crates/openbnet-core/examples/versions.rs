// SPDX-License-Identifier: GPL-3.0-or-later
//! Prints the live build and launch command of every catalog product.
//!
//!     cargo run -p openbnet-core --example versions [region]
//!
//! Talks to the public version service and CDN; needs no account.

use openbnet_core::catalog::TITLES;
use openbnet_core::cdn::fetch_product_config;
use openbnet_core::ribbit::{Region, Ribbit};
use openbnet_core::transport::HttpTransport;

fn main() {
    let wanted = std::env::args().nth(1).unwrap_or_else(|| "us".to_owned());
    let Some(region) = Region::ALL.into_iter().find(|region| region.code() == wanted) else {
        eprintln!("unknown region `{wanted}` (expected us, eu, kr or tw)");
        std::process::exit(2);
    };

    let transport = HttpTransport::new();
    let ribbit = Ribbit::new(&transport, region);
    let mut failures = 0;

    for title in TITLES {
        println!("{}", title.name);
        for variant in title.variants {
            let line = ribbit.version(variant.product).and_then(|version| {
                let cdn = ribbit.cdn(variant.product)?;
                let config = fetch_product_config(&transport, &cdn, &version.product_config)?;
                let launch = match config.game() {
                    Some(game) => format!(
                        "{} {}",
                        config.path_in_install(game).display(),
                        game.launch_arguments.join(" ")
                    ),
                    None => "(no Windows game binary)".to_owned(),
                };
                Ok(format!("{:<24} {}", version.versions_name, launch.trim_end()))
            });
            match line {
                Ok(line) => println!("  {:<16} {line}", variant.product),
                Err(error) => {
                    failures += 1;
                    println!("  {:<16} ERROR: {error}", variant.product);
                }
            }
        }
    }

    if failures > 0 {
        std::process::exit(1);
    }
}
