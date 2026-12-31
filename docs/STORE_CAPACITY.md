# Store capacity scaling (STO-18, ADR-151)

The data-partition store no longer stops at the legacy
16 append slots. A consent format derives the capacity
from the data partition (sectors minus the two journal
headers, capped at 1024) and records it in journal
header bytes 58..62. Format erases every recorded slot
between intent and committed; mount scans exactly the
recorded slots sector-by-sector; appends wrap at the
recorded capacity; AHCI/NVMe armed windows and the
virtio sink bounds use the same number.

Legacy headers (zero capacity field, written before
STO-18) mount as exactly 16 slots and are never
widened. Recorded capacities outside 16..=1024, beyond
the partition, or disagreeing between header slots are
corrupt and block writes. Boot records report the
mounted capacity as `slots=`.

Guest proof: `scripts/test_store_capacity.py` (not yet
CI-wired; STATUS candidate).
