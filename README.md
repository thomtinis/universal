<div align="center">

<img src="images/banner.png" alt="UNIVERSAL: over 200 tools in one app for Windows" width="100%">

[![Licence: MIT](https://img.shields.io/badge/licence-MIT-3457d5)](LICENSE)
![Platform: Windows 11](https://img.shields.io/badge/platform-Windows%2011-3457d5)
![Built with Tauri 2, Rust and SolidJS](https://img.shields.io/badge/built%20with-Tauri%202%20%7C%20Rust%20%7C%20SolidJS-3457d5)
![Status: in development](https://img.shields.io/badge/status-in%20development-946200)

[Download](#download) · [Tools](#tools) · [Automation](#automation) · [Privacy](#privacy) · [Build it](#build-it-yourself) · [Licence](#licence)

</div>

UNIVERSAL replaces a drawer full of small programs and upload websites with one calm desktop app. It converts, edits, sorts and protects your files directly on your computer.

## Download

**[Download the installer for Windows 11](https://github.com/thomtinis/universal/releases/latest)**

Open the `.exe` file and follow the steps. It installs for your user only and needs no administrator rights. This is an early version, so some things are still missing.

> [!NOTE]
> The installer is not signed yet. Windows may show "Windows protected your PC". Then choose **More info** and **Run anyway**. The release page shows a SHA-256 checksum, so you can check your download first.

<table>
<tr>
<td width="50%"><img src="images/editor.png" alt="The image editor with an open picture"><br><b>Edit pictures.</b> Crop, draw, blur and adjust, with undo.</td>
<td width="50%"><img src="images/converter.png" alt="The image converter after converting four pictures"><br><b>Convert in batches.</b> See the saved space for each file.</td>
</tr>
<tr>
<td width="50%"><img src="images/workflow.png" alt="A workflow with two steps"><br><b>Build workflows.</b> Each step can use the result before it.</td>
<td width="50%"><img src="images/home.png" alt="The home page in the light theme"><br><b>Find things quickly.</b> Search, favourites and seven categories, in light or dark.</td>
</tr>
</table>

## Tools

| | Tools | What you can do |
|---|:---:|---|
| **Images** | 24 | Convert, edit and compress pictures, take screenshots, record the screen, work with colors and fonts |
| **Documents** | 29 | Merge, split, redact and fill PDF files, convert Word, e-books and Markdown |
| **Video** | 23 | Convert, trim, merge and crop, add subtitles, make GIFs |
| **Audio** | 14 | Convert, trim and merge, even out volume, reduce noise, edit tags |
| **Files** | 38 | Rename, sort, compare, pack and encrypt files, remove hidden details, automate |
| **Developer** | 40 | Format and check data, work with tables, hashes, patterns and codes |
| **Everyday utilities** | 57 | Units, dates, money, text, timers, passwords and reading aids |

<details>
<summary><b>See all 225 tools</b></summary>
<br>

**Images**<br>
Character browser · Color blindness simulator · Color converter · Compression comparison · Contact sheet · Contrast checker · CSS gradient generator · Favicon and app icons · Font converter · Font file inspector · Font subsetter · Image collage · Image converter · Image editor · Installed fonts · Palette from an image · Palette generator · Pin image on top · Pixel ruler · Screen color picker · Screen recorder · Screenshot · SVG to PNG · Tints and shades generator

**Documents**<br>
Document preview · E-book to text · HTML to Markdown · Images to PDF · Markdown to HTML · Markdown to PDF · PDF comparison · PDF compressor · PDF cropper · PDF details · PDF details editor · PDF form filler · PDF merger · PDF page extractor · PDF page numbers · PDF page order · PDF page rotation · PDF password protection · PDF password removal · PDF redaction · PDF repair · PDF splitter · PDF text extractor · PDF to images · PDF watermark · Subtitle converter · Subtitle timing · Text to PDF · Word to text or Markdown

**Video**<br>
GIF frame editor · GIF frame extractor · GIF resizer and compressor · GIF speed and looping · Images to GIF · Sound extractor · Sound replacer · Subtitle burner · Subtitle extractor · Video and GIF details · Video compressor · Video converter · Video cropper · Video cutter · Video frame extractor · Video merger · Video resizer · Video rotation and flip · Video speed · Video splitter · Video thumbnail maker · Video to GIF · Video trimmer

**Audio**<br>
Audio compressor · Audio converter · Audio merger · Audio speed and pitch · Audio splitter · Audio tag editor · Audio trimmer · Channel extractor · Fade in and fade out · Loudness normalizer · Noise reducer · Silence remover · Volume normalizer · Waveform viewer

**Files**<br>
Archive browser · Change file dates · Command line · Convert archive · Create archive · Document metadata cleaner · Duplicate file finder · Empty folder finder · Explorer right-click menu · File decryption · File encryption · File joiner · File signing · File splitter · Find and replace in files · Folder comparison · Folder listing · Folder size map · Keyboard shortcuts · Large file finder · One-way folder sync · Passphrase generator · Password strength checker · Photo location remover · Privacy report · Rename files · Rename files with regular expressions · Rename photos by date taken · Scheduled jobs · Secure file deletion · Signature check · Signing key creator · Sort files into folders · Two-step code vault · Undo renames and moves · Watched folders · Workflows · Wrong file type finder

**Developer**<br>
Base64 encoder and decoder · Cron expression explainer · CSS, JavaScript and HTML minifier · CSV and JSON converter · CSV cleaner · CSV to Excel · CSV viewer · Excel to CSV · Hash calculator · Hex viewer · HTML entity encoder and decoder · HTML, CSS and JavaScript formatter · JSON formatter and validator · JSON path tester · JSON Schema validator · JWT decoder · Line ending converter · Local network details · Lorem ipsum generator · Markdown preview · Merge CSV files · Mock data generator · Number base converter · Regular expression tester · Semantic version comparison · Split a CSV file · SQL formatter · SQLite database viewer · Subnet calculator · Text and file diff · Text encoding converter · TOML and JSON converter · TypeScript types from JSON · Unix file permission calculator · Unix timestamp converter · URL encoder and decoder · Wi-Fi QR code generator · XML and JSON converter · XML formatter · YAML and JSON converter

**Everyday utilities**<br>
Add or subtract time from a date · Add prefixes, suffixes or numbers · Age calculator · Alt text checker · Area converter · Bill splitter · Calendar event creator · Clipboard history · Compound interest calculator · Countdown timer · Currency calculator · Data size and transfer time · Days between two dates · Energy converter · Extract emails and links · File checksum verifier · Fuel and trip cost calculator · Habit tracker · Length converter · Loan calculator · Morse code translator · Notes · Password generator · Paste as plain text · Percentage calculator · Pomodoro timer · Pressure converter · Printable checklist · Profit margin and markup calculator · QR code and barcode generator · QR code and barcode reader · Random number generator · Random picker and shuffler · Readable text view · Reading ruler · Remove duplicate lines · Remove extra spaces · Savings goal calculator · Scientific calculator · Screen magnifier · Slug generator · Sort lines · Speed converter · Stopwatch · Temperature converter · Text case converter · Text snippets · Time zone converter · To-do lists · UUID generator · VAT calculator · Volume converter · Week number lookup · Weight converter · Word and character counter · Working day calculator · World clock

</details>

Most video tools need [FFmpeg](https://ffmpeg.org), which is not included. The app can download it when you ask, or use a copy you already have.

## Automation

- Chain tools into workflows, where each step uses the result before it.
- Watch folders and run jobs on a schedule.
- Open files from the Explorer right-click menu and set your own keyboard shortcuts.
- Use the tools from the command line:

```powershell
universal-cli run text-case --input "hello world" --style CONSTANT_CASE
```

## Privacy

- **Local.** The tools work on your computer and never upload your files.
- **No account, no ads, no tracking.**
- **Safe for your files.** Converting and editing never overwrites your originals. Results are saved as new files.
- **Online only when needed.** The app goes online for downloads you start yourself, such as FFmpeg, and for the Store and update check once a build has an update address. You can turn the update check off.

## Build it yourself

You need Windows 11, [Node.js](https://nodejs.org), [Rust](https://rustup.rs) and the Microsoft C++ Build Tools with the Windows SDK. Windows 10 is not tested yet.

```powershell
git clone https://github.com/thomtinis/universal.git
cd universal
npm ci
npx tauri build
```

The installer is then in `target\release\bundle\nsis`.

| Folder | Contents |
|---|---|
| `src` | The interface and the tools that run in it (SolidJS, TypeScript) |
| `core` | The tools for images, documents, video, audio and files (Rust) |
| `src-tauri` | The Windows app, the installer and the command line (Tauri) |

## Licence

UNIVERSAL is open source under the [MIT licence](LICENSE). You may use, change and share it, also commercially. The libraries it uses have their own open-source licences, listed in `THIRD-PARTY-LICENSES.txt` on the [release page](https://github.com/thomtinis/universal/releases/latest).
