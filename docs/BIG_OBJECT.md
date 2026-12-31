# Multi-sector named objects (STO-19, ADR-152)

One big object (up to 3840 bytes in 8 chunk sectors of
480 payload bytes) coexists with the FS-01 packed small
objects. The v4 header record carries the descriptor
(name, length, chunk count, generation, first chunk
slot, total and per-chunk CRC-32) in the packed-region
tail; chunk sectors follow the header slot, wrapping at
the mounted capacity.

`fs putbig <name> <len>` materialises the deterministic
generated pattern (byte i = name[0] + i*31 + (i>>8),
wrapping) kernel-side, because the operator input
surface is one 256-byte line. Chunks are written and
flushed first, the header record last, flushed and read
back byte-exact, so a torn put leaves the previous
last-good record and object intact. Span allocation
never overwrites the last-good header or live chunks;
capacity refusal is `fs: full`. `fs getbig <name>`
validates the cached chain against the descriptor CRCs
and replies `fs: <name> len=<n> crc=<hex> chunks=<c>`;
a torn chain replies `fs: error`, a missing name
`fs: missing`. `fs ls` lists the big object with the
small ones and `fs rm <name>` deletes it.

Legacy v1/v2/v3 records decode unchanged; older kernels
class v4 unsupported and never overwrite it (FIX-02).
Guest proof: `scripts/test_big_object.py` (not yet
CI-wired; STATUS candidate).

Chunk staging and CRC validation run in place in the static
workspace with no sector-sized stack temporaries, keeping the
bootstrap-stack headroom gate intact.
