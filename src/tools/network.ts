import { invoke } from "@tauri-apps/api/core";
import type { FormTool } from "./tool.ts";

export const networkTools: FormTool[] = [
  {
    id: "network-adapters",
    category: "Developer",
    name: "Local network details",
    description: "Show the local IP addresses and network adapters of this computer.",
    keywords: "ip address ipconfig mac gateway wifi ethernet",
    needsPage: true,
    manual: true,
    action: "Show",
    note: "Nothing is sent. The list can contain private details, so check it before you share it.",
    fields: [],
    run: () => invoke<string>("network_adapters"),
  },
];
