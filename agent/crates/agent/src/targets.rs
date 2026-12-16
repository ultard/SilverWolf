use reflector::{LookupError, Reflector};

use crate::managed;

const NETWORK_ASSEMBLY: &str = "RPG.Network.MiNet.dll";
const CORE_ASSEMBLY: &str = "mscorlib.dll";

const NET_PACKET: &str = "RPG.Client.NetPacket";
const MEMORY_STREAM: &str = "System.IO.MemoryStream";

/// The game code the capture hooks and the fields it reads.
pub struct NetworkTargets {
    pub deserialize: usize,
    pub serialize: usize,
    pub packet: PacketFields,
    pub stream: StreamFields,
}

pub struct PacketFields {
    cmd_id: usize,
}

pub struct StreamFields {
    buffer: usize,
    origin: usize,
    length: usize,
}

impl NetworkTargets {
    pub fn find(reflector: &Reflector<'_>) -> Result<Self, LookupError> {
        let net_packet = reflector.class(NETWORK_ASSEMBLY, NET_PACKET)?;
        let memory_stream = reflector.class(CORE_ASSEMBLY, MEMORY_STREAM)?;

        Ok(Self {
            deserialize: net_packet.method_code("Deserialize", 2)?,
            serialize: net_packet.method_code("Serialize", 3)?,
            packet: PacketFields {
                cmd_id: net_packet.field_offset("_CmdID")?,
            },
            stream: StreamFields {
                buffer: memory_stream.field_offset("_buffer")?,
                origin: memory_stream.field_offset("_origin")?,
                length: memory_stream.field_offset("_length")?,
            },
        })
    }

    pub fn log(&self, game_assembly_base: usize) {
        log::info!(
            "NetPacket.Deserialize at RVA {:#X}, NetPacket.Serialize at RVA {:#X}",
            self.deserialize - game_assembly_base,
            self.serialize - game_assembly_base,
        );
        log::info!(
            "NetPacket._CmdID at {:#X}; MemoryStream._buffer at {:#X}, _origin at {:#X}, _length at {:#X}",
            self.packet.cmd_id,
            self.stream.buffer,
            self.stream.origin,
            self.stream.length,
        );
    }
}

impl PacketFields {
    /// `_CmdID` keeps the two bytes of the frame header as they are, big-endian.
    ///
    /// # Safety
    ///
    /// `packet` must point to a live `NetPacket`.
    pub unsafe fn cmd_id(&self, packet: usize) -> u16 {
        u16::from_be(unsafe { managed::read(packet, self.cmd_id) })
    }
}

impl StreamFields {
    /// What has been written to the stream.
    ///
    /// # Safety
    ///
    /// `stream` must be null or point to a live `MemoryStream` that the game does not change while the slice lives.
    pub unsafe fn contents<'a>(&self, stream: usize) -> Option<&'a [u8]> {
        if stream == 0 {
            return None;
        }

        let buffer = unsafe { managed::byte_array(managed::read(stream, self.buffer)) }?;
        let origin = usize::try_from(unsafe { managed::read::<i32>(stream, self.origin) }).ok()?;
        let length = usize::try_from(unsafe { managed::read::<i32>(stream, self.length) }).ok()?;

        buffer.get(origin..length)
    }
}
