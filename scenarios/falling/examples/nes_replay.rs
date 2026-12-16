//! Play the same two-controller recording on each machine. Write two button
//! bytes per frame with `record`, then pipe that file to `replay` on each host.
use engine_nes::{
    CartridgeImage, ControllerButtons as Buttons, FrameInput, MachineConfig, NesMachine, StateHash,
};
use scenario_falling::{FALLING_ROM, FALLING_ROM_IDENTITY};
use std::{
    env,
    error::Error,
    hint::black_box,
    io::{self, Read, Write},
    time::Instant,
};

const WARMUP: usize = 120;
const FRAMES: usize = WARMUP + 600;
type Recording = [[u8; 2]; FRAMES];

fn scripted_inputs() -> Recording {
    let mut frames = [[0; 2]; FRAMES];
    frames[30..34].fill([Buttons::START.bits(), 0]);
    for (index, block) in frames[WARMUP..]
        .as_chunks_mut::<60>()
        .0
        .iter_mut()
        .enumerate()
    {
        let (a, b) = if index.is_multiple_of(2) {
            (Buttons::LEFT, Buttons::RIGHT)
        } else {
            (Buttons::RIGHT, Buttons::LEFT)
        };
        block[..12].fill([a.bits(), b.bits()]);
        block[15..20].fill([Buttons::A.bits(), Buttons::B.bits()]);
        block[25..40].fill([(a | Buttons::DOWN).bits(), (b | Buttons::A).bits()]);
    }
    frames
}

fn read_recording(mut input: impl Read) -> io::Result<Recording> {
    let mut frames = [[0; 2]; FRAMES];
    input.read_exact(frames.as_flattened_mut())?;
    if input.read(&mut [0])? != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "extra input frames",
        ));
    }
    Ok(frames)
}

fn measure<T>(operation: impl FnOnce() -> T) -> (T, u128) {
    let start = Instant::now();
    let result = black_box(operation());
    (result, start.elapsed().as_nanos())
}

struct Sample {
    hash: StateHash,
    bytes: usize,
    times_ns: [u128; 5],
}

fn sample(
    machine: &NesMachine,
    restored: &mut NesMachine,
    loaded: &mut NesMachine,
) -> Result<Sample, Box<dyn Error>> {
    let (hash, hash_ns) = measure(|| machine.state_hash());
    let (checkpoint, checkpoint_ns) = measure(|| machine.checkpoint());
    let (result, restore_ns) = measure(|| restored.restore(&checkpoint));
    result?;
    let (save, save_ns) = measure(|| machine.save_state());
    let (result, load_ns) = measure(|| loaded.load_state(&save));
    result?;

    // Keep validation outside the timed calls and the source machine untouched.
    assert_eq!(checkpoint.state_hash(), hash);
    assert_eq!(restored.state_hash(), hash);
    assert_eq!(loaded.state_hash(), hash);
    Ok(Sample {
        hash,
        bytes: save.len(),
        times_ns: [hash_ns, checkpoint_ns, restore_ns, save_ns, load_ns],
    })
}

fn replay(frames: &Recording) -> Result<(), Box<dyn Error>> {
    let image = CartridgeImage::parse(FALLING_ROM)?;
    assert_eq!(image.identity(), FALLING_ROM_IDENTITY);
    let mut machine = NesMachine::power_on(image, MachineConfig::default());
    let mut restored = machine.clone();
    let mut loaded = machine.clone();
    let mut samples = Vec::with_capacity(frames.len());
    for (id, buttons) in frames.iter().enumerate() {
        let input = FrameInput::new(id as u64, buttons.map(Buttons::from_bits));
        machine.run_frame_with_input(input)?;
        samples.push(sample(&machine, &mut restored, &mut loaded)?);
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(
        out,
        "frame,state,bytes,warmup,hash_ns,checkpoint_ns,restore_ns,save_ns,load_ns"
    )?;
    for (id, sample) in samples.iter().enumerate() {
        let [hash, checkpoint, restore, save, load] = sample.times_ns;
        writeln!(
            out,
            "{},{},{},{},{hash},{checkpoint},{restore},{save},{load}",
            id + 1,
            sample.hash,
            sample.bytes,
            id < WARMUP
        )?;
    }
    out.flush()?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    match env::args().nth(1).as_deref() {
        Some("record") => io::stdout().write_all(scripted_inputs().as_flattened())?,
        Some("replay") => replay(&read_recording(io::stdin().lock())?)?,
        _ => return Err("use nes_replay record > INPUT or nes_replay replay < INPUT".into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_has_two_ports_and_requires_exactly_the_expected_frame_count() {
        let trace = scripted_inputs();
        let mut bytes = trace.as_flattened().to_vec();
        assert_eq!(read_recording(&bytes[..]).unwrap(), trace);
        assert_ne!(trace[WARMUP][0], 0);
        assert_ne!(trace[WARMUP][1], 0);
        assert!(read_recording(&bytes[1..]).is_err());
        bytes.push(0);
        assert!(read_recording(&bytes[..]).is_err());
    }

    #[test]
    fn replay_changes_the_picture_and_restores_both_state_formats() {
        let image = CartridgeImage::parse(FALLING_ROM).unwrap();
        let mut played = NesMachine::power_on(image, MachineConfig::default());
        let mut idle = played.clone();
        for (id, buttons) in scripted_inputs()[..50].iter().enumerate() {
            played
                .run_frame_with_input(FrameInput::new(id as u64, buttons.map(Buttons::from_bits)))
                .unwrap();
            idle.run_frame_with_input(FrameInput::new(id as u64, [Buttons::NONE; 2]))
                .unwrap();
        }
        assert!(played.ppu().framebuffer() != idle.ppu().framebuffer());
        let mut restored = idle.clone();
        let result = sample(&played, &mut restored, &mut idle).unwrap();
        assert_eq!(result.hash, played.state_hash());
        assert!(result.bytes <= 128 * 1024);
    }
}
