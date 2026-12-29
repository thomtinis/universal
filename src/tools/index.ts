import { codeTools } from "./code.ts";
import { colorTools } from "./colors.ts";
import { dataTools } from "./data.ts";
import { dateTools } from "./dates.ts";
import { developerTools } from "./developer.ts";
import { audioTools } from "./audio.ts";
import { documentTools } from "./documents.ts";
import { fileTools } from "./files.ts";
import { moneyTools } from "./money.ts";
import { nativeTools } from "./native.ts";
import { networkTools } from "./network.ts";
import { pictureTools } from "./pictures.ts";
import { planningTools } from "./planning.ts";
import { privacyTools } from "./privacy.ts";
import { randomTools } from "./random.ts";
import { readingTools } from "./reading.ts";
import { sheetTools } from "./sheets.ts";
import { textTools } from "./text.ts";
import type { Category, FormTool } from "./tool.ts";
import { unitTools } from "./units.ts";
import { videoTools } from "./video.ts";

export type Tool = Pick<FormTool, "id" | "name" | "description" | "category" | "keywords"> & { form?: FormTool };

export const categories: readonly Category[] = ["Images", "Documents", "Video", "Audio", "Files", "Developer", "Everyday utilities"];

export const formTools: readonly FormTool[] = [
  ...textTools,
  ...randomTools,
  ...dateTools,
  ...planningTools,
  ...unitTools,
  ...moneyTools,
  ...developerTools,
  ...codeTools,
  ...dataTools,
  ...colorTools,
  ...nativeTools,
  ...networkTools,
  ...pictureTools,
  ...sheetTools,
  ...documentTools,
  ...videoTools,
  ...audioTools,
  ...fileTools,
  ...privacyTools,
  ...readingTools,
];

const screenTools = (entries: readonly (readonly [string, string, string, Category])[]): Tool[] =>
  entries.map(([id, name, description, category]) => ({ id, name, description, category }));

export const tools: readonly Tool[] = [
  {
    id: "images",
    name: "Image converter",
    description: "Convert, shrink and compress many images at once.",
    category: "Images",
    keywords: "resize compress picture photo png jpg webp avif heic raw tiff bmp gif ico svg metadata",
  },
  ...screenTools([
    ["image-editor", "Image editor", "Crop, rotate, adjust, draw on and watermark one or many images.", "Images"],
    ["screenshot", "Screenshot", "Capture the screen, a part of it or one window, also after a delay.", "Images"],
    ["screen-recorder", "Screen recorder", "Record the screen or a part of it as a video or GIF.", "Images"],
    ["pixel-ruler", "Pixel ruler", "Measure anything on the screen in pixels.", "Images"],
    ["pin-image", "Pin image on top", "Keep an image on top of all other windows.", "Images"],
    ["compare", "Compression comparison", "Compare file sizes and quality side by side.", "Images"],
    ["color-picker", "Screen color picker", "Pick a color from anywhere on the screen.", "Images"],
    ["fonts", "Installed fonts", "Browse your fonts with your own preview text.", "Images"],
    ["characters", "Character browser", "Find symbols and special characters by name.", "Images"],
    ["document-preview", "Document preview", "Look at PDF, Word, EPUB, Markdown and text files.", "Documents"],
    ["pdf-redaction", "PDF redaction", "Delete private words and areas from a PDF for good.", "Documents"],
    ["pdf-form", "PDF form filler", "Fill in PDF forms and save a copy.", "Documents"],
    ["waveform", "Waveform viewer", "See a recording as a picture and cut out a part.", "Audio"],
    ["archives", "Archive browser", "Look inside, test and extract archives.", "Files"],
    ["folder-map", "Folder size map", "See which folders and files take up the most space.", "Files"],
    ["code-vault", "Two-step code vault", "Keep the codes for two-step sign-in encrypted on this computer.", "Files"],
    ["workflows", "Workflows", "Run several tools one after the other.", "Files"],
    ["watched-folders", "Watched folders", "Process new files in a folder without a click.", "Files"],
    ["schedules", "Scheduled jobs", "Run a workflow at set times.", "Files"],
    ["explorer-menu", "Explorer right-click menu", "Open files with UNIVERSAL from Windows Explorer.", "Files"],
    ["shortcuts", "Keyboard shortcuts", "Open favourite tools from any program.", "Files"],
    ["command-line", "Command line", "Use the tools from a terminal or script.", "Files"],
    ["magnifier", "Screen magnifier", "Enlarge the area around the mouse pointer.", "Everyday utilities"],
    ["reading-ruler", "Reading ruler", "Keep your place with a colored strip on the screen.", "Everyday utilities"],
    ["readable-text", "Readable text view", "Read with your own font, spacing and colors.", "Everyday utilities"],
    ["clipboard-history", "Clipboard history", "Search text you copied earlier. Off by default.", "Everyday utilities"],
    ["snippets", "Text snippets", "Store text you use often and copy it with one click.", "Everyday utilities"],
    ["countdown", "Countdown timer", "Count down and play a sound at the end.", "Everyday utilities"],
    ["pomodoro", "Pomodoro timer", "Switch between focus time and breaks.", "Everyday utilities"],
    ["stopwatch", "Stopwatch", "Measure time and laps.", "Everyday utilities"],
    ["todo", "To-do lists", "Keep simple lists on this computer.", "Everyday utilities"],
    ["notes", "Notes", "Write and search Markdown notes on this computer.", "Everyday utilities"],
    ["habits", "Habit tracker", "Tick off habits and see your streak.", "Everyday utilities"],
    ["markdown", "Markdown preview", "See how Markdown text will look.", "Developer"],
    ["csv-viewer", "CSV viewer", "Sort and filter large tables.", "Developer"],
  ]),
  ...formTools.map((form) => ({ ...form, form })),
];

export function searchTools(query: string, list: readonly Tool[] = tools) {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const matches = (value = "") => words.every((word) => value.toLowerCase().includes(word));
  const byName = list.filter((tool) => matches(tool.name));
  const others = list.filter(
    (tool) => !byName.includes(tool) && matches(`${tool.name} ${tool.description} ${tool.keywords ?? ""}`),
  );
  return [...byName, ...others];
}
