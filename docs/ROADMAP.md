# ZyrOS Roadmap

## 0.0.1 — First kernel entry

- [x] Define the project identity and first target.
- [x] Create a minimal freestanding Rust kernel skeleton.
- [x] Add Limine boot protocol markers.
- [x] Add serial output for QEMU.
- [ ] Build the kernel ELF on the developer machine.
- [ ] Build a bootable ISO.
- [ ] Confirm the expected boot messages in QEMU.

## 0.0.2 — First owned hardware state

Only after 0.0.1 boots reliably:

- Request and inspect the bootloader memory map.
- Validate the handoff data.
- Establish a minimal kernel-owned memory map abstraction.

## Later milestones (not implementation commitments yet)

- CPU exceptions and IDT.
- Physical page allocator.
- Virtual memory management.
- Minimal scheduler and task model.
- IPC and isolated user-space services.
- Device abstraction and selected drivers.
- Modular service manager.
- AI coordination service, outside the kernel.
- Adaptive user interface and application compatibility layers.
- Additional architecture ports.
