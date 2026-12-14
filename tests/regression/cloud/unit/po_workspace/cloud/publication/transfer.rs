use super::*;
use core::prelude::v1::test;

const MIB: f64 = 1024. * 1024.;

/// Shaped exactly like `LC_ALL=C git push --progress` stderr, captured
/// from Git 2.50: preparation lines, then "Writing objects" redrawn in
/// place with `\r`, bytes and rate appearing once Git has measured them.
pub(crate) const PUSH_STDERR: &str = concat!(
    "Enumerating objects: 42, done.\n",
    "Counting objects:  50% (21/42)\rCounting objects: 100% (42/42), done.\n",
    "Delta compression using up to 10 threads\n",
    "Compressing objects: 100% (42/42), done.\n",
    "Writing objects:   2% (1/42)\r",
    "Writing objects:  45% (19/42), 4.50 MiB | 1.02 MiB/s\r",
    "Writing objects:  97% (41/42), 10.95 MiB | 1.01 MiB/s\r",
    "Writing objects: 100% (42/42), 11.45 MiB | 1.00 MiB/s, done.\n",
    "Total 42 (delta 0), reused 0 (delta 0), pack-reused 0 (from 0)\n",
    "To https://api.puppyone.test/git/project-1.git\n",
    " * [new branch]      0123456 -> main\n",
);

fn mib(value: f64) -> Option<u64> {
    Some((value * MIB).round() as u64)
}

/// A clock that moves a second each time it is read.
fn ticking() -> impl FnMut() -> Instant {
    let base = Instant::now();
    let mut ticks = 0;
    move || {
        ticks += 1;
        base + Duration::from_secs(ticks)
    }
}

fn read(stderr: &[&[u8]], now: impl FnMut() -> Instant) -> Vec<Transfer> {
    let mut readings = Vec::new();
    let mut reader = ProgressReader::new(|t| readings.push(t), now);
    for chunk in stderr {
        reader.write(chunk);
    }
    drop(reader);
    readings
}

/// `reads how much is sent and how fast from Git's own progress line`.
#[test]
fn reads_the_share_bytes_and_rate_from_gits_progress_line() {
    let readings = read(&[PUSH_STDERR.as_bytes()], ticking());
    assert_eq!(
        readings,
        [
            // Before Git has measured anything there is only the share.
            Transfer {
                percent: 2,
                sent_bytes: None,
                bytes_per_second: None
            },
            Transfer {
                percent: 45,
                sent_bytes: mib(4.5),
                bytes_per_second: mib(1.02)
            },
            Transfer {
                percent: 97,
                sent_bytes: mib(10.95),
                bytes_per_second: mib(1.01)
            },
            Transfer {
                percent: 100,
                sent_bytes: mib(11.45),
                bytes_per_second: mib(1.)
            },
        ]
    );
}

/// `survives a progress line split across pipe chunks`.
#[test]
fn a_line_split_across_pipe_chunks_still_reads() {
    let bytes: Vec<&[u8]> = PUSH_STDERR.as_bytes().chunks(1).collect();
    let readings = read(&bytes, ticking());
    let shares: Vec<u8> = readings.iter().map(|r| r.percent).collect();
    assert_eq!(shares, [2, 45, 97, 100]);
}

/// `holds redraws to the interval, but never drops the finish`.
#[test]
fn redraws_wait_for_the_interval_but_the_finish_never_does() {
    let base = Instant::now();
    let readings = read(&[PUSH_STDERR.as_bytes()], move || base);
    let shares: Vec<u8> = readings.iter().map(|r| r.percent).collect();
    assert_eq!(shares, [2, 100]);
}

/// `keeps the last measured bytes and rate when a redraw omits them`.
#[test]
fn a_redraw_without_numbers_keeps_the_last_measured_ones() {
    let readings = read(
        &[b"Writing objects:  40% (4/10), 2.00 MiB | 1.00 MiB/s\rWriting objects:  50% (5/10)\r"],
        ticking(),
    );
    assert_eq!(
        readings.last(),
        Some(&Transfer {
            percent: 50,
            sent_bytes: mib(2.),
            bytes_per_second: mib(1.)
        })
    );
}

/// `never lets a failing listener reach the push`.
#[test]
fn a_failing_listener_never_reaches_the_push() {
    let mut reader = ProgressReader::new(|_| panic!("window gone"), ticking());
    reader.write(PUSH_STDERR.as_bytes());
}

/// `leaves only Git's diagnostic once the progress redraws are removed`.
#[test]
fn only_gits_diagnostic_is_left_without_the_redraws() {
    let before = PUSH_STDERR.split("Total").next().unwrap();
    let stderr = format!(
        "{before}remote: Resolving deltas: 100% (3/3)\r\n\
             error: RPC failed; HTTP 413 curl 22 The requested URL returned error: 413\n\
             fatal: the remote end hung up unexpectedly\n"
    );
    assert_eq!(
        strip_progress_output(&stderr),
        "error: RPC failed; HTTP 413 curl 22 The requested URL returned error: 413\n\
             fatal: the remote end hung up unexpectedly"
    );
}
