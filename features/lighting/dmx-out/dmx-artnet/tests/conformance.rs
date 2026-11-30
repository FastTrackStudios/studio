//! The real sender keeps the DMX output's promises, on loopback only:
//! it binds 127.0.0.1 on ports the system picks and sends by unicast to a
//! loopback socket each promise holds.

dmx_out_conformance::suite!(|| dmx_artnet::service::ArtnetOut::loopback("conformance"));
