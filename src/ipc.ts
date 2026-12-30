import { invoke } from "@tauri-apps/api/core";

export interface FillSummary {
  grossPnlCents: number;
  totalCostsCents: number;
  netPnlCents: number;
}

export interface AppStatus {
  appName: string;
  appVersion: string;
  ipcTransport: string;
  calcStatus: string;
  sampleSummary: FillSummary;
}

export async function fetchAppStatus(): Promise<AppStatus> {
  return invoke<AppStatus>("get_app_status");
}

export function formatCents(cents: number): string {
  const sign = cents < 0 ? "-" : "";
  const absCents = Math.abs(cents);
  const dollars = Math.floor(absCents / 100);
  const remainder = String(absCents % 100).padStart(2, "0");
  return `${sign}$${dollars}.${remainder}`;
}
