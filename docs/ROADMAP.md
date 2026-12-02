# ZyrOS Roadmap

## 0.0.1 — First kernel entry

- [x] Define the project identity and first target.
- [x] Create a minimal freestanding Rust kernel skeleton.
- [x] Add Limine boot protocol markers.
- [x] Add serial output for QEMU.
- [x] Build the kernel ELF in CI.
- [x] Build a bootable ISO in CI.
- [x] Confirm the expected boot messages in QEMU.

## 0.0.2 — Inspect the bootloader memory map

- [x] Add the Limine memory-map request.
- [x] Validate the response pointer and entry array.
- [x] Validate entry pointers, non-zero lengths, address overflow, ordering, and 4 KiB alignment for usable/reclaimable regions.
- [x] Add a small allocation-free kernel-side memory-map view.
- [x] Print memory-map entries to the serial console.
- [x] Require memory-map validation in the QEMU smoke test.

The checklist above describes the implementation. Treat the milestone as complete only after the GitHub Actions build and QEMU smoke test pass on the pushed commit.

## 0.0.3 — CPU exceptions and diagnostics (planned)

- [ ] Add a minimal Global Descriptor Table only if required by the chosen interrupt setup.
- [ ] Install an Interrupt Descriptor Table.
- [ ] Add exception handlers that report vector and error code over serial.
- [ ] Add a QEMU test that deliberately triggers a controlled exception in a dedicated test build.

## Later milestones (not implementation commitments yet)

- Physical frame allocator.
- Virtual memory management owned by ZyrOS.
- Minimal scheduler and task model.
- IPC and isolated user-space services.
- Device abstraction and selected drivers.
- Modular service manager.
- AI coordination service, outside the kernel.
- Adaptive user interface and application compatibility layers.
- Additional architecture ports.
