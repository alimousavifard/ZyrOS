# PCI controller inventory

Candidate under ZYR.02.01, platform discovery. The production engine
takes a single bus-zero snapshot before legacy virtio setup on the
bootstrap CPU. It reports counts and the first slot, function and packed
device/vendor ID for each class. The high 16 bits of the ID encode the
device. The low 16 bits encode the vendor.

| Controller | Class / subclass / programming interface |
|---|---|
| SATA AHCI | 01 / 06 / 01 |
| NVMe | 01 / 08 / 02 |
| USB xHCI | 0c / 03 / 30 |

The scanner receives only a read callback. The existing PCI mechanism
selects an address via CF8 and reads CFC. The inventory performs no PCI
configuration data writes, BAR access, MMIO mapping or DMA setup. It
does not enumerate secondary buses, enable controllers, probe disks or
provide keyboard input. A zero count describes bus zero only. Unavailable
functions, retry responses and non-endpoint headers are skipped.

One scan needs at most 768 configuration reads and four serial records.
Storage is fixed for three classes with no heap or retained frames.
The independent legacy driver still decides if a data disk is usable.
Reverting this change removes the observations without changing the disk
format, boot media or ABI.

## Reproduce

Run on the Linux development host with Rust and QEMU installed.

```bash
mkdir -p build
rustc --edition=2021 --test src/drivers/pci/inventory.rs -o build/test-inventory
build/test-inventory
ZYROS_SCENARIO=serial bash scripts/build.sh
bash scripts/make-iso.sh
python3 scripts/test_pci_controllers.py
```

The model covers absent and sparse functions, a multifunction bridge,
programming interfaces, a missing header and the maximum 256 endpoints.
The q35 guest test expects AHCI at 00:1f.2. The second boot adds an
NVMe controller without a namespace at 00:05.0 and xHCI at 00:06.0.
Both boots must keep the data disk absent, claim zero storage DMA frames
and shut down cleanly. Logs are in build/sto-guest-pci-chipset.log and
build/sto-guest-pci-extra.log. Record exact CI before acceptance.
