# Tide R2 artwork

These seven WebP files come from the supplied Tide R2 executable artwork extraction. They keep the original pixel dimensions and transparency where the source uses alpha.

| File | Original pixels | Use |
| --- | ---: | --- |
| `tide_02_1670x942.webp` | 1670 × 942 | Standard home image and theme center preview |
| `tide_03_1774x887.webp` | 1774 × 887 | Character archive banner |
| `tide_04_1536x1024.webp` | 1536 × 1024 | Tidal Letters title mark |
| `tide_05_1536x1024.webp` | 1536 × 1024 | Swallow post office badge |
| `tide_06_1536x1024.webp` | 1536 × 1024 | Six entry stamps in a 3 × 2 atlas |
| `tide_07_3340x1884.webp` | 3340 × 1884 | High resolution home image for 2K and 4K displays |
| `tide_08_1672x941.webp` | 1672 × 941 | Character archive close view |

The six stamp cells occupy equal 512 × 512 regions. The renderer samples each cell with a half-pixel inset to prevent neighboring artwork from bleeding across its edges.

WebP encoding used quality 95 and compression level 6. The seven files total 3,795,542 bytes, down from 20,728,406 bytes of source PNG data. `Cargo.toml` enables PNG, JPEG, and WebP decoding.

No font files are stored in this directory. Tide R2 uses the existing local read-only font lookup and system font fallback.
