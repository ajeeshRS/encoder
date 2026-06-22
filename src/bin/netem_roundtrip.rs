use {
    constellation_encoder::{ConstellationEncoder, EncoderParams, ReedSolomonCache},
    std::{
        env,
        net::UdpSocket,
        thread,
        time::{Duration, Instant},
    },
};

const ADDRESS: &str = "127.0.0.1:39095";
const MAGIC: [u8; 4] = *b"PSHR";
const HEADER_SIZE: usize = 10;

fn test_data(len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| (i.wrapping_mul(31) ^ (i >> 3)) as u8)
        .collect()
}

fn parse_bytes() -> usize {
    let mut args = env::args().skip(1);
    let mut bytes = EncoderParams::CONSTELLATION.max_pslice_size() - 17;
    while let Some(arg) = args.next() {
        if arg == "--bytes" {
            bytes = args
                .next()
                .expect("--bytes requires a value")
                .parse()
                .expect("--bytes must be an integer");
        } else {
            panic!("unknown argument: {arg}");
        }
    }
    bytes
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let params = EncoderParams::CONSTELLATION;
    let original = test_data(parse_bytes());
    let cache = ReedSolomonCache::default();
    let encoder = ConstellationEncoder::new(params, &cache)?;
    let encoded = encoder.encode(&original)?;

    let receiver = UdpSocket::bind(ADDRESS)?;
    receiver.set_read_timeout(Some(Duration::from_millis(300)))?;
    let sender = UdpSocket::bind("127.0.0.1:0")?;
    let started = Instant::now();

    let receive_task = thread::spawn(move || -> std::io::Result<_> {
        let mut received = vec![None; params.total_pshreds()];
        let mut original_len = None;
        let mut packet = vec![0; HEADER_SIZE + params.pshred_payload_size];
        loop {
            match receiver.recv_from(&mut packet) {
                Ok((len, _)) if len == packet.len() && packet[..4] == MAGIC => {
                    let index = u16::from_le_bytes(packet[4..6].try_into().unwrap()) as usize;
                    if index < received.len() {
                        original_len =
                            Some(u32::from_le_bytes(packet[6..10].try_into().unwrap()) as usize);
                        received[index] = Some(packet[HEADER_SIZE..].to_vec());
                    }
                }
                Ok(_) => {}
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    break;
                }
                Err(error) => return Err(error),
            }
        }
        Ok((original_len, received))
    });

    for (index, pshred) in encoded.pshreds.iter().enumerate() {
        let mut packet = Vec::with_capacity(HEADER_SIZE + pshred.len());
        packet.extend_from_slice(&MAGIC);
        packet.extend_from_slice(&(index as u16).to_le_bytes());
        packet.extend_from_slice(&(encoded.original_len as u32).to_le_bytes());
        packet.extend_from_slice(pshred);
        sender.send_to(&packet, ADDRESS)?;
    }

    let (original_len, received) = receive_task
        .join()
        .map_err(|_| "receiver thread panicked")??;
    let received_count = received.iter().filter(|pshred| pshred.is_some()).count();
    let recovered = encoder.decode(original_len.unwrap_or_default(), received)?;
    if recovered != original {
        return Err("round-trip data mismatch".into());
    }
    println!(
        "PASS sent={} received={} lost={} bytes={} elapsed_ms={}",
        params.total_pshreds(),
        received_count,
        params.total_pshreds() - received_count,
        original.len(),
        started.elapsed().as_millis(),
    );
    Ok(())
}
