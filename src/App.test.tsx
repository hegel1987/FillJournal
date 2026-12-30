import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import { formatCents } from "./ipc";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

describe("App", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("renders the scaffold heading and invokes the Rust status command", async () => {
    invokeMock.mockResolvedValueOnce({
      appName: "FillJournal",
      appVersion: "0.1.0",
      ipcTransport: "tauri-ipc",
      calcStatus: "filljournal-calc placeholder ready",
      sampleSummary: {
        grossPnlCents: 12500,
        totalCostsCents: 575,
        netPnlCents: 11925,
      },
    });

    const user = userEvent.setup();
    render(<App />);

    expect(screen.getByRole("heading", { name: "FillJournal" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Check Rust Backend" }));

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith("get_app_status");
    });

    expect(await screen.findByText("tauri-ipc")).toBeInTheDocument();
    expect(screen.getByText("filljournal-calc placeholder ready")).toBeInTheDocument();
    expect(screen.getByText("$119.25")).toBeInTheDocument();
  });

  it("displays an error alert if the IPC call fails", async () => {
    invokeMock.mockRejectedValueOnce(new Error("Tauri IPC unavailable"));

    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("button", { name: "Check Rust Backend" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("Tauri IPC unavailable");
  });
});

describe("formatCents", () => {
  it("formats positive, zero, and negative amounts", () => {
    expect(formatCents(11925)).toBe("$119.25");
    expect(formatCents(0)).toBe("$0.00");
    expect(formatCents(-5250)).toBe("-$52.50");
  });
});
