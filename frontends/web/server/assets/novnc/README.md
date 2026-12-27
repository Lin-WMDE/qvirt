# noVNC

The VNC client of the page's screen: `core` and `vendor/pako` of
[noVNC](https://github.com/novnc/noVNC) 1.7.0, unchanged, without the two files of `vendor/pako`
that nothing there imports (`constants.js`, `gzheader.js`). `../screen.js` is the only user.

From `https://github.com/novnc/noVNC/archive/refs/tags/v1.7.0.tar.gz`, sha256
`b1003a11b6e6e8d8f7f5e5586daae7f8ca651d8aee0aa155ff9ac841c48f52c6`. `core` is under the MPL 2.0
(`LICENSE.txt`, `LICENSE.MPL-2.0`), `vendor/pako` under the MIT license (`vendor/pako/LICENSE`).
