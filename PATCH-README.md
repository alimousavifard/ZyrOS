ZyrOS 0.0.35 — detached 4 KiB page protection patch

Base: the ZyrOS 0.0.34 source package after the maintainer-confirmed successful
Build and QEMU boot-test workflow.

The patch adds DetachedPageTable::protect_4k, a RegisteredAddressSpace adapter,
QEMU permission-transition checks, and release/architecture documentation.
The operation is detached-only and does not flush TLBs. It does not scan all
physical aliases; callers must audit aliases before granting execute.

Apply from the repository root:
  git pull --ff-only origin main
  git apply --check ZyrOS_0.0.35_detached_page_protection.patch
  git apply ZyrOS_0.0.35_detached_page_protection.patch
  git diff --check
  git add -A
  git commit -m "Add detached 4 KiB page protection"
  git push origin main

Do not mark 0.0.35 accepted until the exact pushed commit passes the full
GitHub Actions workflow, including normal boot, exception, IST1, and CR3 rollback.
