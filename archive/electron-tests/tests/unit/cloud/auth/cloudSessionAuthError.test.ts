import { describe, expect, it } from "vitest";
import zhSettings from "../../../../locales/renderer/zh-Hans/settings.json";
import enSettings from "../../../../locales/renderer/en/settings.json";
import {
  formatDesktopCloudAuthError,
  isSecureStorageUnavailableError,
  resolveSecureStorageErrorKey,
} from "../../../../src/lib/cloudSession";

function makeTranslator(catalog: Record<string, string>) {
  return (id: string) => catalog[id.replace(/^settings\./, "")] ?? id;
}

describe("cloudSession secure credential storage error formatting", () => {
  it("recognizes structured and IPC-serialized secure storage failures", () => {
    expect(isSecureStorageUnavailableError("anything", { code: "SECURE_STORAGE_UNAVAILABLE" })).toBe(true);
    expect(isSecureStorageUnavailableError(new Error("Error invoking remote method 'cloud-session:start-oauth': Error: Secure credential storage is unavailable on this device."))).toBe(true);
    expect(isSecureStorageUnavailableError(new Error("Secure credential storage is using the unprotected Linux basic_text backend."))).toBe(true);
    expect(isSecureStorageUnavailableError(new Error("Cloud sign-in expired. Please try again."))).toBe(false);
  });

  it("picks OS-specific guidance keys and localizes them into zh-Hans and en", () => {
    expect(resolveSecureStorageErrorKey("x", { code: "SECURE_STORAGE_UNAVAILABLE", reason: "linux_basic_text" }, "darwin"))
      .toBe("settings.account.error.secureStorageLinux");
    expect(resolveSecureStorageErrorKey("x", { code: "SECURE_STORAGE_UNAVAILABLE" }, "darwin"))
      .toBe("settings.account.error.secureStorageMac");
    expect(resolveSecureStorageErrorKey("x", { code: "SECURE_STORAGE_UNAVAILABLE" }, "win32"))
      .toBe("settings.account.error.secureStorageWindows");
    expect(resolveSecureStorageErrorKey("x", { code: "SECURE_STORAGE_UNAVAILABLE" }, "linux"))
      .toBe("settings.account.error.secureStorageLinux");
    expect(resolveSecureStorageErrorKey("x", { code: "SECURE_STORAGE_UNAVAILABLE" }, "unknown"))
      .toBe("settings.account.error.secureStorageUnavailable");

    const tZh = makeTranslator(zhSettings);
    const zhMessage = formatDesktopCloudAuthError(
      "Secure credential storage is unavailable on this device.",
      tZh,
      { code: "SECURE_STORAGE_UNAVAILABLE" },
    );
    expect(zhMessage).toContain("安全凭据存储不可用");
    expect(zhMessage).not.toContain("Secure credential storage is unavailable");

    const tEn = makeTranslator(enSettings);
    const enLinux = formatDesktopCloudAuthError(
      "Secure credential storage is using the unprotected Linux basic_text backend.",
      tEn,
      { code: "SECURE_STORAGE_UNAVAILABLE", reason: "linux_basic_text" },
    );
    expect(enLinux).toContain("GNOME Keyring");
  });
});
