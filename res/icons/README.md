# Icons QVirt installs

`hicolor/scalable/apps` holds the application icon and the machine icons no icon theme has, so
that a machine shows its system's logo on any theme: `install-qvirt` puts every file there into
the hicolor theme, which every theme falls back to. Their names are in
`qvirt_lib::icons::OWN`. A theme's own `distributor-logo` is the logo of the host's system, not
of a guest's, and no machine wears it any more.

The logos are trademarks of their owners; QVirt shows them only to name the system a machine
runs.

| File | Source | License | Changes |
|---|---|---|---|
| `distributor-logo-alpine.svg` | [Alpine_Linux.svg](https://commons.wikimedia.org/wiki/File:Alpine_Linux.svg) on Wikimedia Commons, a vector copy of the logo on alpinelinux.org | Public domain: the logo does not meet the threshold of originality | The hexagon of the logo alone, 54 of 64 pixels wide, with white behind its mountains so that they show on a dark background |
| `distributor-logo-armbian.svg` | [Armbian_logo.svg](https://commons.wikimedia.org/wiki/File:Armbian_logo.svg) on Wikimedia Commons, from [armbian/build](https://github.com/armbian/build) | Public domain: the logo does not meet the threshold of originality | The first letter A of the logo with its triangle, on a light disc |
| `tux.svg` | [tux.svg](https://github.com/garrett/Tux) by Garrett LeSage, after Larry Ewing's Tux, refined by IFo Hancroft | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | A square 64 pixel canvas around the drawing |

## Adding an icon

Put the SVG here under the name the machine wears, add the name to `qvirt_lib::icons::OWN`
and `ICONS`, and record its source and license in the table above. A full-colour logo only,
square, 64 pixels; its license must allow it in a GPL-3.0 repository.
