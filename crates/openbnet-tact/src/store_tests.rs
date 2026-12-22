// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::time::{Duration, Instant};
use crate::blte::fixtures::encode;

/// An object of about `size` bytes, different for each `seed`.
/// Opens the storage in `dir`, waiting while it is busy: a process that
/// another test starts holds a copy of the lock until it has started, so
/// one opened again right after it was closed may still be locked.
fn open(dir: &Path) -> Store {
    let give_up = Instant::now() + Duration::from_secs(5);
    loop {
        match Store::open(dir) {
            Err(Error::StorageBusy(_)) if Instant::now() < give_up => {
                std::thread::sleep(Duration::from_millis(10));
            }
            result => return result.unwrap(),
        }
    }
}

fn object(seed: u32, size: usize) -> (Key, Vec<u8>) {
    let mut plain = Vec::with_capacity(size);
    let mut state = seed;
    while plain.len() < size {
        state = jenkins::hash(&state.to_le_bytes(), seed);
        plain.extend_from_slice(&state.to_le_bytes());
    }
    let blte = encode(&plain);
    (blte::encoding_key(&blte).unwrap(), blte)
}

fn files(dir: &Path) -> Vec<String> {
    let names = fs::read_dir(dir).unwrap().map(|f| f.unwrap().file_name());
    let mut names: Vec<_> = names.map(|name| name.to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// No two entries share a byte, and none lies in free space.
fn assert_sound(store: &Store) {
    let mut state = store.state();
    let mut extents = Vec::new();
    for bucket in &mut state.buckets {
        bucket.merge();
        extents.extend(bucket.entries.iter().map(extent_of));
    }
    for (&(archive, offset), &size) in &state.space.by_place {
        extents.push(Extent { archive, offset, size });
    }
    extents.extend(&state.released);
    extents.sort();
    for pair in extents.windows(2) {
        assert!(pair[0].archive != pair[1].archive || pair[0].end() <= u64::from(pair[1].offset));
    }
}

#[test]
fn objects_survive_a_flush_and_a_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let objects: Vec<_> = (0..300).map(|n| object(n, 100 + n as usize * 7)).collect();
    for (key, blte) in &objects {
        assert!(!store.contains(key));
        store.write(key, blte).unwrap();
        assert_eq!(store.read(key).unwrap(), *blte);
    }
    store.flush().unwrap();
    assert_sound(&store);
    let used = store.used_bytes();
    drop(store);

    let store = open(dir.path());
    assert_eq!(store.used_bytes(), used);
    for (key, blte) in &objects {
        assert_eq!(store.size_of(key), Some(blte.len() as u32));
        assert_eq!(store.read(key).unwrap(), *blte);
    }
    assert!(store.verify(&mut |_, _| true).is_empty());
    let names = files(dir.path());
    assert_eq!(names.len(), 17);
    assert_eq!((names[0].as_str(), names[16].as_str()), ("0000000001.idx", "data.000"));
    assert!(matches!(store.read(&Key([9; 16])), Err(Error::NotStored(_))));
}

#[test]
fn the_files_have_the_official_layout() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let (key, blte) = object(1, 64);
    store.write(&key, &blte).unwrap();
    store.flush().unwrap();

    let data = fs::read(dir.path().join("data.000")).unwrap();
    assert_eq!(data.len(), PREFIX as usize + HEADER + blte.len());
    for bucket in 0..BUCKETS {
        let index = fs::read(dir.path().join(format!("{bucket:02x}00000001.idx"))).unwrap();
        assert_eq!(index.len(), INDEX_STEP);
        let entries = parse_index(&index, bucket).unwrap();
        let prefix = entries.iter().find(|entry| is_prefix(extent_of(entry))).unwrap();
        let at = extent_of(prefix);
        assert_eq!((at.archive, at.offset, at.size), (0, (bucket * HEADER) as u32, 30));
        let mut header = [0; HEADER];
        header.copy_from_slice(&data[at.offset as usize..][..HEADER]);
        assert!(check_header(&header, &key_of(prefix), at).is_some());
        assert_eq!(header[20..22], [1, 0]);
        assert_eq!((bucket_of(&key_of(prefix)) + 1) % BUCKETS, bucket);
    }
    let mut reversed = data[PREFIX as usize..][..16].to_vec();
    reversed.reverse();
    assert_eq!(reversed, key.0);
}

/// Headers a storage of the official client has, at their places.
#[test]
fn headers_have_the_official_checksums() {
    let cases = [
        (0, 0, "fe66367e8acbeb7345992f47950000081e00000001008e80415e0917de14"),
        (0, 30, "fe66367e8acbeb7345992f47950000071e00000001007cecd3f1cfea9ee2"),
        (139, 0, "fe66367e8acbeb7345992f4795008b0b1e0000000100b22a548dbe7ecbc7"),
        (47, 30, "b8e2efdcda1b28891bf83605ec002f031e000000010093f97d460ce101a0"),
    ];
    for (archive, offset, hex) in cases {
        let mut expected = [0; HEADER];
        hex::decode_to_slice(hex, &mut expected).unwrap();
        let mut id = [0; 13];
        for (to, from) in id.iter_mut().zip(expected[..13].iter().rev()) {
            *to = *from;
        }
        let key = prefix_key(&id, archive, offset as usize / HEADER);
        let at = Extent { archive, offset, size: 30 };
        assert_eq!(hex::encode(object_header(&key, at, 1)), hex);
    }
}

/// The official client's headers often have nine bytes of the key only.
#[test]
fn objects_with_a_short_key_are_read() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let (key, blte) = object(1, 300);
    store.write(&key, &blte).unwrap();
    let at = store.find(&key).unwrap();
    let mut padded = Key::default();
    padded.0[..SHORT].copy_from_slice(&key.0[..SHORT]);
    write_at(dir.path(), at, &object_header(&padded, at, 0)).unwrap();
    assert_eq!(store.read(&key).unwrap(), blte);
    assert!(store.verify(&mut |_, _| true).is_empty());
}

#[test]
fn an_interrupted_write_loses_only_what_was_not_flushed() {
    let dir = tempfile::tempdir().unwrap();
    let (first, second, third) = (object(1, 500), object(2, 900), object(3, 700));
    let store = open(dir.path());
    store.write(&first.0, &first.1).unwrap();
    store.flush().unwrap();
    store.write(&second.0, &second.1).unwrap();
    drop(store);
    fs::write(dir.path().join("0300000002.idx.tmp"), b"half").unwrap();

    let store = open(dir.path());
    assert!(store.contains(&first.0) && !store.contains(&second.0));
    store.write(&third.0, &third.1).unwrap();
    assert_eq!(store.read(&first.0).unwrap(), first.1);
    store.flush().unwrap();
    assert!(store.verify(&mut |_, _| true).is_empty());
    assert!(files(dir.path()).iter().all(|name| !name.ends_with(".tmp")));
}

#[test]
fn missing_data_is_not_listed() {
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (object(1, 500), object(2, 900));
    let store = open(dir.path());
    store.write(&first.0, &first.1).unwrap();
    store.write(&second.0, &second.1).unwrap();
    store.flush().unwrap();
    drop(store);
    let data = OpenOptions::new().write(true).open(dir.path().join("data.000")).unwrap();
    data.set_len(u64::from(PREFIX) + 700).unwrap();

    let store = open(dir.path());
    assert!(store.contains(&first.0) && !store.contains(&second.0));
    store.write(&second.0, &second.1).unwrap();
    store.flush().unwrap();
    assert_eq!(store.read(&second.0).unwrap(), second.1);
    assert_sound(&store);
}

#[test]
fn a_damaged_index_is_told_apart() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let objects: Vec<_> = (0..64).map(|n| object(n, 50)).collect();
    for (key, blte) in &objects {
        store.write(key, blte).unwrap();
    }
    store.flush().unwrap();
    drop(store);
    let damaged = dir.path().join("0500000001.idx");
    let mut bytes = fs::read(&damaged).unwrap();
    bytes[INDEX_ENTRIES + 3] ^= 1;
    fs::write(&damaged, bytes).unwrap();

    let Err(Error::DamagedIndex { path, .. }) = Store::open(dir.path()) else {
        panic!("opened a damaged index");
    };
    assert_eq!(path, damaged);
    fs::remove_file(path).unwrap();
    let store = open(dir.path());
    let lost: Vec<_> = objects.iter().filter(|(key, _)| !store.contains(key)).collect();
    assert!(!lost.is_empty() && lost.len() < objects.len());
    for (key, blte) in lost {
        store.write(key, blte).unwrap();
    }
    store.flush().unwrap();
    for (key, blte) in &objects {
        assert_eq!(store.read(key).unwrap(), *blte);
    }
}

/// How many headers of data files the indexes list.
fn listed_prefixes(store: &Store) -> usize {
    let mut state = store.state();
    let count = |bucket: &mut Bucket| {
        bucket.merge();
        bucket.entries.iter().filter(|entry| is_prefix(extent_of(entry))).count()
    };
    state.buckets.iter_mut().map(count).sum()
}

#[test]
fn a_lost_index_does_not_lose_the_headers_of_data_files() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let (key, blte) = object(1, 50);
    store.write(&key, &blte).unwrap();
    store.flush().unwrap();
    assert_eq!(listed_prefixes(&store), BUCKETS);
    drop(store);
    fs::remove_file(dir.path().join("0500000001.idx")).unwrap();
    let store = open(dir.path());
    store.flush().unwrap();
    drop(store);
    let store = open(dir.path());
    assert_eq!(listed_prefixes(&store), BUCKETS);
    assert_sound(&store);
}

#[test]
fn an_object_that_is_still_arriving_is_not_there_yet() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let objects: Vec<_> = (0..64).map(|n| object(n, 50)).collect();
    for (key, blte) in &objects {
        store.write(key, blte).unwrap();
    }
    store.flush().unwrap();
    drop(store);
    // The official client lists it with its size, and with what has arrived.
    let (key, blte) = &objects[7];
    let bucket = bucket_of(&short(key));
    let path = dir.path().join(format!("{bucket:02x}00000001.idx"));
    let mut entries = parse_index(&fs::read(&path).unwrap(), bucket).unwrap();
    let index = entries.iter().position(|entry| entry[..SHORT] == short(key)).unwrap();
    let mut partial = extent_of(&entries[index]);
    partial.size = HEADER as u32;
    entries.insert(index + 1, entry(&short(key), partial));
    fs::write(&path, index_bytes(bucket, &entries)).unwrap();

    let store = open(dir.path());
    for (other, _) in &objects {
        assert_eq!(store.contains(other), other != key);
    }
    assert_sound(&store);
    store.write(key, blte).unwrap();
    store.flush().unwrap();
    drop(store);
    let store = open(dir.path());
    assert_eq!(store.read(key).unwrap(), *blte);
    assert!(store.verify(&mut |_, _| true).is_empty());
}

#[test]
fn freed_space_is_used_again_but_only_after_a_flush() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let objects: Vec<_> = (0..40).map(|n| object(n, 1000)).collect();
    for (key, blte) in &objects {
        store.write(key, blte).unwrap();
    }
    store.flush().unwrap();
    let size = || fs::metadata(dir.path().join("data.000")).unwrap().len();
    let before = size();
    let kept: BTreeSet<ShortKey> = objects.iter().step_by(2).map(|(key, _)| short(key)).collect();
    let freed = store.retain(&|key| kept.contains(key));
    assert!(freed > 20 * 1000);
    assert!(!store.contains(&objects[1].0) && store.contains(&objects[2].0));

    // The index files on the disk still name the old objects.
    let (key, blte) = object(1000, 900);
    store.write(&key, &blte).unwrap();
    assert!(size() > before);
    store.flush().unwrap();
    let grown = size();
    for seed in 2000..2010 {
        let (key, blte) = object(seed, 900);
        store.write(&key, &blte).unwrap();
    }
    assert_eq!(size(), grown);
    store.flush().unwrap();
    assert_sound(&store);
    assert!(store.verify(&mut |_, _| true).is_empty());
    for (key, blte) in objects.iter().step_by(2) {
        assert_eq!(store.read(key).unwrap(), *blte);
    }
}

#[test]
fn empty_data_files_at_the_end_are_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let (first, second) = (object(1, 500), object(2, 500));
    store.write(&first.0, &first.1).unwrap();
    // As if the first data file were full.
    store.state().space = Space::default();
    store.write(&second.0, &second.1).unwrap();
    store.flush().unwrap();
    assert!(files(dir.path()).contains(&"data.001".to_owned()));

    store.retain(&|key| *key == short(&first.0));
    assert!(files(dir.path()).contains(&"data.001".to_owned()));
    store.flush().unwrap();
    assert!(!files(dir.path()).contains(&"data.001".to_owned()));
    drop(store);
    let store = open(dir.path());
    assert!(store.contains(&first.0) && !store.contains(&second.0));
    assert!(store.state().buckets.iter().all(|bucket| !bucket.is_changed));
}

#[test]
fn several_threads_can_write_during_flushes() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    thread::scope(|scope| {
        for part in 0..4 {
            let store = &store;
            scope.spawn(move || {
                for n in 0..150 {
                    let (key, blte) = object(part * 1000 + n, 300 + n as usize);
                    store.write(&key, &blte).unwrap();
                    if n % 50 == part {
                        store.flush().unwrap();
                    }
                }
            });
        }
    });
    store.flush().unwrap();
    assert_sound(&store);
    drop(store);
    let store = open(dir.path());
    for part in 0..4 {
        for n in 0..150 {
            let (key, blte) = object(part * 1000 + n, 300 + n as usize);
            assert_eq!(store.read(&key).unwrap(), blte);
        }
    }
}

#[test]
fn damage_is_found_and_repaired() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let objects: Vec<_> = (0..30).map(|n| object(n, 400)).collect();
    for (key, blte) in &objects {
        store.write(key, blte).unwrap();
    }
    store.flush().unwrap();
    let (key, blte) = &objects[7];
    let at = store.find(key).unwrap();
    write_at(dir.path(), Extent { offset: at.offset + at.size - 1, ..at }, &[!blte[blte.len() - 1]])
        .unwrap();
    assert!(store.read(key).is_err());
    let mut last = (0, 0);
    let damaged = store.verify(&mut |done, total| {
        last = (done, total);
        true
    });
    assert_eq!((damaged, last.0), (vec![short(key)], last.1));
    store.write(key, blte).unwrap();
    store.flush().unwrap();
    assert!(store.verify(&mut |_, _| true).is_empty());
    assert_sound(&store);
    // Ends early without hanging.
    store.verify(&mut |_, _| false);
}

#[test]
fn a_storage_has_one_owner_and_no_stale_shmem() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SHMEM), b"old").unwrap();
    let store = open(dir.path());
    assert!(matches!(Store::open(dir.path()), Err(Error::StorageBusy(_))));
    assert!(dir.path().join(SHMEM).exists());
    store.flush().unwrap();
    assert!(!dir.path().join(SHMEM).exists());
    let names = files(dir.path());
    // Nothing has changed, so nothing is written.
    store.flush().unwrap();
    assert_eq!(files(dir.path()), names);
    let (key, _) = object(1, 10);
    assert!(store.write(&key, &object(2, 10).1).is_err());
}

#[test]
fn a_program_with_an_open_file_is_noticed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.000");
    fs::write(&path, b"data").unwrap();
    assert!(!is_in_use(dir.path()));
    let mut child = std::process::Command::new("sleep")
        .arg("60")
        .stdin(File::open(&path).unwrap())
        .spawn()
        .unwrap();
    let seen = is_in_use(dir.path());
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(seen);
}

/// Reads the storage of a real game without writing to it:
/// `OPENBNET_STORE=<folder> cargo test --release -- --ignored real_storage`.
#[test]
#[ignore = "needs an installed game"]
fn a_real_storage_is_understood() {
    let dir = PathBuf::from(std::env::var_os("OPENBNET_STORE").expect("OPENBNET_STORE"));
    let before = files(&dir);
    let store = Store::open(&dir).unwrap();
    assert_sound(&store);
    let mut objects = Vec::new();
    {
        let state = store.state();
        let mut prefixes = 0;
        for (index, bucket) in state.buckets.iter().enumerate() {
            let official = fs::read(dir.join(format!("{index:02x}{:08x}.idx", bucket.version)));
            assert!(index_bytes(index, &bucket.entries) == official.unwrap(), "bucket {index}");
            assert!(!bucket.is_changed);
            for entry in bucket.entries.iter() {
                let (key, at) = (key_of(entry), extent_of(entry));
                if is_prefix(at) {
                    let own = prefix_key(&state.id, at.archive, index);
                    assert_eq!(short(&own), key);
                    let mut official = [0; HEADER];
                    let file = File::open(archive_path(&dir, at.archive)).unwrap();
                    file.read_exact_at(&mut official, u64::from(at.offset)).unwrap();
                    assert_eq!(object_header(&own, at, 1), official);
                    prefixes += 1;
                } else {
                    assert_eq!(bucket_of(&key), index);
                    objects.push((at, key));
                }
            }
        }
        assert_eq!(prefixes, state.archives.len() * BUCKETS);
    }
    objects.sort_unstable();
    let step = (objects.len() / 20_000).max(1);
    let sample: Vec<_> = objects.iter().step_by(step).collect();
    let damaged = sample.iter().filter(|(at, key)| read_object(&dir, key, *at).is_err());
    let damaged: Vec<_> = damaged.collect();
    println!(
        "{} objects, {} bytes, {} checked, {} damaged: {:?}",
        objects.len(),
        store.used_bytes(),
        sample.len(),
        damaged.len(),
        damaged.first().map(|(at, key)| (at, read_object(&dir, key, *at).err()))
    );
    println!("in use: {}", is_in_use(&dir));
    drop(store);
    assert_eq!(files(&dir), before);
}

/// The sizes of indexes the official client wrote, whose entries end there.
#[test]
fn an_index_has_room_from_the_next_page_on() {
    for (end, size) in [
        (0x28, 0x10000),
        (0x27fdc, 0x30000),
        // 0x7800 fit after these too, but not from the page's end.
        (0x28240, 0x40000),
        (0x218a3a, 0x230000),
        (0x2178b8, 0x220000),
        (0x12d1d4, 0x140000),
    ] {
        assert_eq!(index_size(end), size, "{end:#x}");
    }
}

#[test]
fn an_index_with_too_little_room_is_written_again() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let (key, blte) = object(1, 100);
    store.write(&key, &blte).unwrap();
    store.flush().unwrap();
    drop(store);
    let path = |dir: &Path| {
        let bucket = format!("{:02x}", bucket_of(&short(&key)));
        let name = files(dir).into_iter().find(|name| name.starts_with(&bucket)).unwrap();
        dir.join(name)
    };
    let before = path(dir.path());
    let bytes = fs::read(&before).unwrap();
    fs::write(&before, &bytes[..0x8000]).unwrap();
    let marker = dir.path().join(REPAIR_MARKER);
    fs::write(&marker, "0|\n").unwrap();
    assert!(mend(dir.path()).unwrap());
    assert!(!marker.exists());
    let store = open(dir.path());
    assert_eq!(store.read(&key).unwrap(), blte);
    drop(store);
    assert_ne!(path(dir.path()), before);
    assert!(fs::read(path(dir.path())).unwrap() == bytes);

    // What the game finds wrong with a good one is for others to repair.
    fs::write(&marker, "0|\n").unwrap();
    let files_before = files(dir.path());
    assert!(!mend(dir.path()).unwrap());
    assert!(marker.exists() && files(dir.path()) == files_before);
}

/// `OPENBNET_MEND` is a copy of a storage.
#[test]
#[ignore = "needs a storage"]
fn a_real_storage_is_mended() {
    let dir = std::path::PathBuf::from(std::env::var("OPENBNET_MEND").unwrap());
    let started = Instant::now();
    println!("mended: {} in {:?}", mend(&dir).unwrap(), started.elapsed());
    let started = Instant::now();
    assert!(!mend(&dir).unwrap());
    println!("looked at in {:?}", started.elapsed());
}
