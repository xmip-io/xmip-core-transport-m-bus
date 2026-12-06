# xmip-core-transport-m-bus

M-Bus (Meter-Bus) is the wired metering bus of EN 13757: heat, water, gas and electricity meters on a two-wire line, a master asking and one meter at a time answering. One Stream is the variable data records a meter holds, across as many telegrams as it takes, with no ceiling. A Send Location writes a Stream to a meter, a long frame at a time by `SND_UD` (send user data), each acknowledged; a Receive Location reads the Stream a meter holds by `REQ_UD2` (request user data, class 2), answered by `RSP_UD` (respond user data). Meters on the serial technology's multi-drop bus stand in for the line in tests (ADR-0051). A technology of [xmip-core-transport](https://github.com/xmip-io/xmip-core-transport).

## The line

A Location's address is the serial port the meter is on, `/dev/ttyUSB0` or
`COM3`. The master transmits a telegram and receives the meter's answer
through that one port, which `xmip-core-transport-serial` keeps open between
the two, so an answer that comes before the receive is read. Every read
waits the Location's `timeout`, and a meter that sends nothing in that time
did not answer; a write to the port waits the port's own 5 s.

A send goes to the Location's `meter`, or to the primary address a target
names, `mbus://<line>/7` (read by `net::Target`).

Every M-Bus Location on a node naming one port reads its meter through that
port's one handle (ADR-0064, amendment 2026-11-15): the master hands what the
node's Locations share on to its line (`Configured::shared_by`,
`Line::shared_on`), so several meters on one multi-drop bus, each its own
Location, are all read. Each telegram and its answer are one exchange on the
line (`Line::exchange`), the port held across both, so a meter's answer
reaches only the master that asked; each exchange runs at its own Location's
`baud`.

The frame count bit (EN 13757-2) is the meter's, by its primary address: on a
node it is kept with the port, under its path in what the node's Locations
share, so every Location reaching a meter alternates one bit (the owner,
2026-11-15). It is held across each call, toggled once the meter answered, and
set for the meter's next call by its link reset (`SND_NKE`). On a line nothing is
shared on, the bits are the Location's own.

## Acknowledgement

A receive is a read, `REQ_UD2` answered by `RSP_UD`, which consumes nothing
at the meter: it keeps holding the Stream. The verdict therefore has nothing
to tell the meter, whichever it is: a receive cycle that did not complete loses
nothing, and the next read finds the Stream again. The Stream arrives whole.

## Security

- **The wire.** The host's, on receive and on send: a serial line, protected
  by the bus it is wired to.
- **What it presents.** Nothing: the crate declares no frame, so an M-Bus
  Location naming a secret is refused as its node starts.
- **Not spoken yet.** EN 13757-7's security modes, which encrypt and
  authenticate a telegram (open problem 278).

## The declaration

`src/declaration.rs` declares the settings and the scheme `mbus`, which `Configured` reads; the crate builds with its `declaration` feature alone, as the capability's guide says: [The declaration](https://github.com/xmip-io/xmip-core-transport/blob/main/doc/adding-a-transport.md#the-declaration). `baud`'s default, `declaration::BAUD`, is declared there and the code takes it from there; `timeout`'s is the serial port's wait, `serial::declaration::TIMEOUT`, taken by the serial technology's own `declaration` feature.

| setting | side | default | what it sets |
| --- | --- | --- | --- |
| `meter` | both | required | the meter's primary address, 0 to 250 |
| `baud` | both | 2400 | the line's rate, 300 to 38,400 baud |
| `timeout` | both | 5 s | how long a silent meter is waited for |

## Verification

The included workflow is manual-only and calls the versioned shared workflow at
`xmip-io/.github@v1`.
