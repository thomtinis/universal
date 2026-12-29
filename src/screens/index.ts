import type { Component } from "solid-js";
import { CommandLine, ExplorerMenu, GlobalShortcuts, Schedules, WatchedFolders, Workflows } from "./Automation";
import { ClipboardHistory, Snippets } from "./Clipboard";
import { Characters, ColorPicker, CompressionComparison, FontBrowser } from "./Design";
import { DocumentPreview, PdfForm, PdfRedaction } from "./Documents";
import { ArchiveBrowser, FolderMap } from "./Files";
import { ImageEditor } from "./ImageEditor";
import { CsvViewer } from "./CsvViewer";
import { MarkdownPreview } from "./Markdown";
import { Habits, Notes, TodoLists } from "./Planner";
import { PinImage, PixelRulerTool, ScreenRecorder, Screenshot } from "./Screen";
import { MagnifierTool, ReadableText, ReadingRulerTool } from "./Reading";
import { Vault } from "./Vault";
import { Waveform } from "./Waveform";
import { Countdown, Pomodoro, Stopwatch } from "./Timers";

export const screens: Record<string, Component> = {
  "clipboard-history": ClipboardHistory,
  snippets: Snippets,
  countdown: Countdown,
  pomodoro: Pomodoro,
  stopwatch: Stopwatch,
  todo: TodoLists,
  notes: Notes,
  habits: Habits,
  markdown: MarkdownPreview,
  "csv-viewer": CsvViewer,
  "document-preview": DocumentPreview,
  "pdf-redaction": PdfRedaction,
  "pdf-form": PdfForm,
  waveform: Waveform,
  archives: ArchiveBrowser,
  "folder-map": FolderMap,
  "image-editor": ImageEditor,
  screenshot: Screenshot,
  "screen-recorder": ScreenRecorder,
  "pixel-ruler": PixelRulerTool,
  "pin-image": PinImage,
  compare: CompressionComparison,
  "color-picker": ColorPicker,
  fonts: FontBrowser,
  characters: Characters,
  "code-vault": Vault,
  workflows: Workflows,
  "watched-folders": WatchedFolders,
  schedules: Schedules,
  "explorer-menu": ExplorerMenu,
  shortcuts: GlobalShortcuts,
  "command-line": CommandLine,
  magnifier: MagnifierTool,
  "reading-ruler": ReadingRulerTool,
  "readable-text": ReadableText,
};
