## djay-pro-bridge

The SYSTEM ONE keepalive, SysEx fragment, and protobuf wire-format handling in this project are adapted from `kyleawayan/djay-pro-bridge`, branch `poc/system-one-telemetry`:

<https://github.com/kyleawayan/djay-pro-bridge/tree/poc/system-one-telemetry>

Copyright (c) 2026 Kyle Awayan. Used under the MIT License.

MIT License

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## encdr

The S8 USB/HID descriptor in `descriptors/ni_kontrol_s8.json` is adapted from
the NI Kontrol S8 descriptor distributed with `encdr` 0.9.5. `encdr` is
Copyright (C) its contributors and is licensed under GNU GPL version 3 or any
later version. The project is therefore distributed under GPL-3.0-or-later.
Source: <https://github.com/RufusIbiza/Encdr>.

## Kontrol S8 protocol documentation

The additional report-ID and relative-encoder facts are based on the protocol
documentation by gusgustavodj in `kontrol-s8-protocol`, licensed CC BY 4.0:
<https://github.com/gusgustavodj/kontrol-s8-protocol>.

The S8 HID mapping reference is `kontrol-s8-mixxx-mappings`:
<https://github.com/gusgustavodj/kontrol-s8-mixxx-mappings>.
No mapping source code from that repository is included here.

## Screen design reference

The layout of `src/skia_screen.rs` is informed by the S8 deck layouts in
`traktor-kontrol-screens` by Erik Minekus:
<https://github.com/ErikMinekus/traktor-kontrol-screens>.
The browser screen is a separate Skia port of the reference's S8 list layout
and columns, adapted to SYSTEM ONE library telemetry. No QML source or image
assets from that repository are included here.

## Kontrol S5 hardware layout

The S5 descriptor uses HID report positions and LED offsets documented in
[varyform/kontrol-s5, S5Layout](https://github.com/varyform/kontrol-s5/blob/73fb128b5105cb061435a3f8f4dcb8235166cab5/Sources/S5Kit/Layout.swift),
which credits [Serveny’s S5 HID notes](https://github.com/Serveny/mixxx-traktor-s5-mapping/blob/main/docs/hid-reports.md).
The descriptor retains Encdr 0.9.18’s S5 USB interfaces, screen definitions
and device quirks. Control names reflect the bridge’s djay assignments.
