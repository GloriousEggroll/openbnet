// SPDX-License-Identifier: GPL-3.0-or-later
//! Shows the installed Protons and the one used by default.

use openbnet_runner::proton;

fn main() {
    for found in proton::installed() {
        println!("{:<28} {}", found.name, found.path.display());
    }
    println!("default: {}", proton::proton_path(None, None, None).unwrap_or_default());
}
