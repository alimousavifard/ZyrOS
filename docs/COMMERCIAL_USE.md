# Commercial use and licensing strategy

## 1. Commercial use is permitted

Project-authored ZyrOS source and documentation are dual-licensed under
`MIT OR Apache-2.0`. A recipient may choose either license for each covered
copy or distribution, subject to that license's conditions.

Both options permit commercial activity, including:

- selling products that contain or are based on covered ZyrOS code;
- using ZyrOS in paid services, appliances, servers, edge devices and OEM
  integrations;
- modifying the code and distributing modified or proprietary applications
  that incorporate it;
- charging for support, hosting, integration, customization, maintenance,
  hardware, or a distribution package.

The MIT option requires preservation of its copyright and permission notice.
The Apache-2.0 option requires a copy of the license, preservation of relevant
notices, notices in modified files, and preservation of applicable NOTICE
attributions. Apache-2.0 also provides an express patent license subject to
its terms. Neither option is a copyleft license and neither imposes a general
source-publication obligation merely because the covered code is used in a
commercial product.

## 2. What this does and does not make exclusive

The permissive license is deliberately commercial-friendly, but it is
**non-exclusive**. Other recipients may also use, modify, sell, redistribute,
or build commercial products from the same covered source under MIT or
Apache-2.0.

The copyright holder may separately sell services, distributions, support,
OEM arrangements, or a different commercial license for code whose rights it
controls. A permissive license already granted to a recipient cannot be
withdrawn from that recipient for the copy already received.

If the project later wants to offer a proprietary license covering community
contributions, the project must have sufficient rights from each contributor.
The included `CONTRIBUTOR_LICENSE_AGREEMENT_TEMPLATE.md` is a starting point
for a future CLA; it is not active until the rights-holder identity is filled
in, the text is legally reviewed, and the project explicitly adopts a signing
process. A DCO sign-off alone does not grant relicensing rights.

## 3. Trademarks and product identity

MIT and Apache-2.0 do not grant rights to use the ZyrOS name, logo, domain,
product marks, or other project branding as an endorsement. Descriptive use
and the license's own notice requirements remain subject to applicable law.
The project may separately publish a trademark policy.

## 4. Scope and third-party materials

The project license covers only project-authored material and external source
adaptations for which the repository records valid permission. It does not
relicense Cargo dependencies, Limine, toolchains, firmware, fonts, assets,
logos, or other external components. Each such component retains its own
license and notice requirements.

The RHELMA-derived adaptations are identified in the root `NOTICE` and
`docs/LICENSING.md`. Before a public commercial distribution, verify that the
written authorization expressly covers commercial use, redistribution, and
sublicensing under MIT or Apache-2.0, and retain the source snapshot evidence.
If the permission is narrower, obtain expanded permission or replace the
adapted material before release. Do not assume that permission to reuse
selected source grants rights to the RHELMA name, brand, unrelated code, or
future RHELMA versions.

## 5. Practical release checklist

Before a commercial or public release:

1. Identify the actual copyright holder(s) in the license notices.
2. Verify written permission for every adapted external source area.
3. Generate the dependency license report from both Cargo workspaces.
4. Include required third-party license texts and NOTICE attributions.
5. Review bootloader, firmware, tool and asset distribution terms separately.
6. Keep ZyrOS trademarks and product branding separate from the code license.
7. Obtain legal review for OEM, patent, trademark, and proprietary licensing
   agreements where those are part of the commercial model.
