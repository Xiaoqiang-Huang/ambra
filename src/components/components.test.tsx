import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  Button,
  GlassCard,
  Modal,
  StatusDot,
  ToastContainer,
  toast,
  useToastStore,
} from "./index";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  act(() => {
    useToastStore.getState().clearToasts();
  });
});

describe("Atomic UI Components", () => {
  it("renders Button variants, sizes, and loading state", () => {
    const onClick = vi.fn();
    const { rerender } = render(
      <Button variant="primary" size="md" onClick={onClick}>
        Save
      </Button>,
    );

    const btn = screen.getByRole("button", { name: "Save" });
    expect(btn).toHaveClass("ambra-btn--primary", "ambra-btn--md");
    fireEvent.click(btn);
    expect(onClick).toHaveBeenCalledTimes(1);

    rerender(
      <Button variant="danger" size="sm" loading>
        Deleting
      </Button>,
    );
    const loadingBtn = screen.getByRole("button", { name: "Deleting" });
    expect(loadingBtn).toBeDisabled();
    expect(loadingBtn).toHaveClass("ambra-btn--danger", "ambra-btn--sm");
  });

  it("renders GlassCard with surface props", () => {
    render(
      <GlassCard elevated interactive padding="lg" as="section">
        Card Body
      </GlassCard>,
    );
    const card = screen.getByText("Card Body");
    expect(card.tagName).toBe("SECTION");
    expect(card).toHaveClass(
      "ambra-glass-card--elevated",
      "ambra-glass-card--interactive",
      "ambra-glass-card--pad-lg",
    );
  });

  it("renders accessible Modal and closes via Escape, backdrop click, or close button", () => {
    const onClose = vi.fn();
    const { rerender } = render(
      <Modal
        open
        onClose={onClose}
        title="Consent"
        footer={<Button onClick={onClose}>OK</Button>}
      >
        <p>Modal content</p>
      </Modal>,
    );

    expect(screen.getByRole("dialog")).toHaveAttribute("aria-modal", "true");
    expect(screen.getByText("Consent")).toBeInTheDocument();

    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByTestId("ambra-modal-backdrop"));
    expect(onClose).toHaveBeenCalledTimes(2);

    fireEvent.click(screen.getByRole("button", { name: "关闭弹窗" }));
    expect(onClose).toHaveBeenCalledTimes(3);

    rerender(
      <Modal open={false} onClose={onClose} title="Consent">
        <p>Hidden</p>
      </Modal>,
    );
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("renders StatusDot for all ScreenSense states", () => {
    const states = [
      "off",
      "active",
      "paused",
      "afk",
      "privacy_blocked",
    ] as const;

    render(
      <div>
        {states.map((st) => (
          <StatusDot key={st} state={st} label={st} size="md" />
        ))}
      </div>,
    );

    for (const st of states) {
      expect(screen.getByText(st)).toBeInTheDocument();
    }
  });

  it("renders ToastContainer and supports manual & timed dismissal", () => {
    vi.useFakeTimers();
    render(<ToastContainer />);
    expect(screen.queryByTestId("ambra-toast-container")).toBeNull();

    act(() => {
      toast.success("Saved note", "Done", 2000);
      toast.error("Failed", "Error", 0);
    });

    expect(screen.getByTestId("ambra-toast-container")).toBeInTheDocument();
    expect(screen.getByText("Saved note")).toBeInTheDocument();
    expect(screen.getByText("Failed")).toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(2100);
    });
    expect(screen.queryByText("Saved note")).toBeNull();
    expect(screen.getByText("Failed")).toBeInTheDocument();

    act(() => {
      fireEvent.click(screen.getByRole("button", { name: "关闭通知" }));
    });
    expect(screen.queryByTestId("ambra-toast-container")).toBeNull();
  });
});
