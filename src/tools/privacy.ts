import { invoke } from "@tauri-apps/api/core";
import { wordlist as czech } from "@scure/bip39/wordlists/czech.js";
import { wordlist as english } from "@scure/bip39/wordlists/english.js";
import { wordlist as french } from "@scure/bip39/wordlists/french.js";
import { wordlist as italian } from "@scure/bip39/wordlists/italian.js";
import { wordlist as portuguese } from "@scure/bip39/wordlists/portuguese.js";
import { wordlist as spanish } from "@scure/bip39/wordlists/spanish.js";
import { zxcvbn, zxcvbnOptions } from "@zxcvbn-ts/core";
import * as common from "@zxcvbn-ts/language-common";
import * as en from "@zxcvbn-ts/language-en";
import { report, type FileReply } from "./audio.ts";
import { randomBelow } from "./random.ts";
import { check, choice, folder, lines, number, once, password, path, paths, readWhole, text, type FormTool, type Values } from "./tool.ts";

const wordLists: Record<string, readonly string[]> = { English: english, French: french, Italian: italian, Spanish: spanish, Portuguese: portuguese, Czech: czech };
const page = { category: "Files", needsPage: true } as const;
const lost = "A lost password cannot be recovered by anyone. Keep it in a safe place.";
const list = (value: string) => value.split("\n").filter(Boolean);
const beside = "New files are saved beside the originals, which stay unchanged.";

function chosen(value: string) {
  const files = list(value);
  if (!files.length) throw new Error("Choose at least one file first.");
  return files;
}

function samePassword(values: Values) {
  if (values.password !== values.again) throw new Error("The two passwords are different.");
  return values.password;
}

export function passphrase(values: Values) {
  const words = wordLists[values.words];
  const count = readWhole(values.count, "Words", 4, 24);
  const picked = Array.from({ length: count }, () => words[randomBelow(words.length)].normalize("NFC"));
  const shown = values.capitals ? picked.map((word) => word[0].toLocaleUpperCase() + word.slice(1)) : picked;
  const number = values.number ? [String(randomBelow(100))] : [];
  const bits = Math.floor(count * Math.log2(words.length) + (values.number ? Math.log2(100) : 0));
  return { text: [...shown, ...number].join(values.separator === "Space" ? " " : values.separator), notice: `About ${bits} bits of randomness. ${bits < 70 ? "Use at least 7 words for important accounts." : "This is strong."}` };
}

const verdicts = ["Very weak", "Weak", "Fair", "Strong", "Very strong"];
let prepared = false;

export function passwordStrength({ password: value }: Values) {
  if (!value) return "";
  if (!prepared) {
    zxcvbnOptions.setOptions({ translations: en.translations, graphs: common.adjacencyGraphs, dictionary: { ...common.dictionary, ...en.dictionary } });
    prepared = true;
  }
  const { score, crackTimesDisplay, feedback, guessesLog10 } = zxcvbn(value.slice(0, 100));
  return [
    `Strength: ${verdicts[score]}`,
    `Guesses needed: about 10^${Math.round(guessesLog10)}`,
    `Time to guess a well-stored password: ${crackTimesDisplay.offlineSlowHashing1e4PerSecond}`,
    `Time to guess a badly stored password: ${crackTimesDisplay.offlineFastHashing1e10PerSecond}`,
    ...(feedback.warning ? ["", feedback.warning] : []),
    ...feedback.suggestions,
  ].join("\n");
}

export const privacyTools: FormTool[] = [
  {
    ...page,
    id: "encrypt-files",
    name: "File encryption",
    description: "Lock files with a password.",
    keywords: "encrypt age protect secret security",
    action: "Encrypt",
    cancels: true,
    note: `${lost} ${beside} Files use the open age format, so other age programs can open them too.`,
    fields: [paths("files", "Files"), password("password", "Password, at least 8 characters"), password("again", "Repeat the password")],
    run: async (values) => report(await invoke<FileReply[]>("lock_files", { paths: chosen(values.files), password: samePassword(values), open: false })),
  },
  {
    ...page,
    id: "decrypt-files",
    name: "File decryption",
    description: "Open files that were locked with a password.",
    keywords: "decrypt age unlock security",
    action: "Decrypt",
    cancels: true,
    note: beside,
    fields: [paths("files", "Encrypted files"), password("password", "Password")],
    run: async (values) => report(await invoke<FileReply[]>("lock_files", { paths: chosen(values.files), password: values.password, open: true })),
  },
  {
    category: "Files",
    id: "passphrase",
    name: "Passphrase generator",
    description: "Create a password from random words that are easier to remember.",
    keywords: "password diceware words security",
    action: "Create",
    fields: [
      number("count", "Words", "7"),
      choice("words", "Word list", Object.keys(wordLists)),
      choice("separator", "Between the words", ["-", "Space", ".", "_"]),
      check("capitals", "Start words with a capital letter"),
      check("number", "Add a number"),
    ],
    run: passphrase,
  },
  {
    category: "Files",
    id: "password-strength",
    name: "Password strength checker",
    description: "See how hard a password is to guess. It never leaves this computer.",
    keywords: "security check weak",
    note: "This is an estimate. It cannot tell whether a password was stolen before.",
    fields: [password("password", "Password")],
    run: passwordStrength,
  },
  {
    ...page,
    id: "photo-location",
    name: "Photo location remover",
    description: "Remove the place, or all hidden details, from many photos.",
    keywords: "gps exif metadata privacy batch",
    action: "Clean photos",
    cancels: true,
    note: `${beside} The picture itself is copied without quality loss. Comments, camera maker notes, editing notes, content credentials and hidden extra pictures are always removed, because they can hold places too. Works with JPG, PNG and WEBP.`,
    fields: [paths("files", "Photos"), choice("what", "Remove", ["Only the location", "All hidden details"])],
    run: async (values) => report(await invoke<FileReply[]>("clean_photos", { paths: chosen(values.files), clean: values.what === "Only the location" ? "location" : "everything" })),
  },
  {
    ...page,
    id: "document-cleaner",
    name: "Document metadata cleaner",
    description: "Remove author names and other hidden details from PDF and Office files.",
    keywords: "word excel powerpoint docx xlsx pptx odt privacy author",
    action: "Clean documents",
    cancels: true,
    note: `${beside} Comments and tracked changes stay, but the names of their authors are removed or replaced. Names inside the text stay. Digital signatures become invalid. Details of pictures inside a PDF are not changed.`,
    fields: [paths("files", "Documents"), password("password", "Password, only if a PDF needs one")],
    run: async (values) => {
      const [replies, unclean] = await invoke<[FileReply[], string[]]>("clean_documents", { paths: chosen(values.files), password: values.password });
      const done = report(replies);
      return unclean.length ? { ...done, notice: `${done.notice}\nThese parts could not be cleaned and may still hold details:\n${unclean.join("\n")}` } : done;
    },
  },
  {
    ...page,
    id: "privacy-report",
    name: "Privacy report",
    description: "Show hidden details in a photo, document or sound file.",
    keywords: "metadata exif gps author security",
    action: "Check file",
    note: "No findings do not prove that a file has no secrets. Some programs hide details in their own way.",
    fields: [path("file", "File"), password("password", "Password, only if a PDF needs one")],
    run: async (values) => {
      if (!values.file) throw new Error("Choose a file first.");
      const found = await invoke<{ group: string; name: string; value: string }[]>("privacy_report", { path: values.file, password: values.password });
      if (!found.length) return "No hidden details were found.";
      const groups = [...new Set(found.map(({ group }) => group))].sort((a, b) => Number(b === "Location") - Number(a === "Location"));
      const output = groups.map((group) => `${group}\n${found.filter((entry) => entry.group === group).map(({ name, value }) => `  ${name}: ${value}`).join("\n")}`).join("\n\n");
      return { text: output, notice: groups.includes("Location") ? "This file shows where it was made." : undefined };
    },
  },
  {
    ...page,
    id: "signing-keys",
    name: "Signing key creator",
    description: "Create a key pair to sign files.",
    keywords: "signature minisign security",
    action: "Create keys",
    note: `Give the .pub file to others so they can check your signatures. Never share the .key file. ${lost}`,
    fields: [folder("folder", "Folder"), text("name", "Name of the key", "my-key"), password("password", "Password, at least 8 characters"), password("again", "Repeat the password")],
    run: async (values) => {
      if (!values.folder) throw new Error("Choose a folder first.");
      const [secret, open] = await invoke<[string, string]>("create_keys", { folder: values.folder, name: values.name, password: samePassword(values) });
      return `Secret key: ${secret}\nPublic key: ${open}`;
    },
  },
  {
    ...page,
    id: "sign-files",
    name: "File signing",
    description: "Prove that files come from you and were not changed.",
    keywords: "signature minisign security",
    action: "Sign",
    cancels: true,
    note: "The signature is saved beside each file as .minisig. The programs minisign can check it too.",
    fields: [paths("files", "Files"), path("key", "Secret key"), password("password", "Password of the key"), text("comment", "Comment, visible to others")],
    run: async (values) => {
      if (!values.key) throw new Error("Choose your secret key first.");
      return report(await invoke<FileReply[]>("sign_files", { paths: chosen(values.files), key: values.key, password: values.password, comment: values.comment }));
    },
  },
  {
    ...page,
    id: "verify-signature",
    name: "Signature check",
    description: "Check whether a signed file is unchanged and who signed it.",
    keywords: "signature minisign verify security",
    action: "Check signature",
    note: "Get the public key from a place you trust, not from the same place as the file.",
    fields: [path("file", "File"), path("signature", "Signature, if it is not beside the file"), path("keyFile", "Public key file"), lines("key", "Or paste the public key")],
    run: async (values) => {
      if (!values.file) throw new Error("Choose a file first.");
      if (!values.keyFile && !values.key.trim()) throw new Error("Choose or paste a public key.");
      const comment = await invoke<string>("verify_file", { path: values.file, signature: values.signature || null, keyFile: values.keyFile || null, key: values.key });
      return `The signature is valid. The file was not changed.\nSigned comment: ${comment}`;
    },
  },
  {
    ...page,
    id: "secure-delete",
    name: "Secure file deletion",
    description: "Overwrite files before they are deleted.",
    keywords: "shred erase wipe security",
    action: "Delete for good",
    cancels: true,
    note: "On SSDs, USB sticks and memory cards, old copies can survive because the drive writes to new places. The same is true for backups, cloud folders, earlier versions and temporary files. Only full drive encryption such as BitLocker protects those. This cannot be undone.",
    fields: [paths("files", "Files"), once("sure", "I want to delete these files for good")],
    run: async (values) => {
      const files = chosen(values.files);
      if (!values.sure) return { text: files.join("\n"), notice: `Preview: ${files.length} files would be deleted for good. Tick the box to confirm.` };
      const replies = await invoke<FileReply[]>("shred_files", { paths: files });
      const failed = replies.filter((reply) => reply.error);
      return { text: replies.filter((reply) => !reply.error).map((reply) => `Deleted: ${reply.input}`).join("\n"), notice: failed.map((reply) => `Not deleted: ${reply.input}: ${reply.error}`).join("\n") || undefined };
    },
  },
];
