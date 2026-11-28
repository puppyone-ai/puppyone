import { useEffect, useState } from "react";
import { useLocalization } from "@puppyone/localization/react";
import { openCloudApp } from "../../../lib/cloudApi";
import {
  getCachedDesktopCloudAuthState,
  isSecureStorageUnavailableError,
  onDesktopCloudAuthError,
  onDesktopCloudAuthStateChanged,
  resolveSecureStorageErrorKey,
  startDesktopCloudOAuth,
  supportsDesktopCloudOAuth,
} from "../../../lib/cloudSession";
import {
  cloudMessage,
  formatCloudMessage,
  type CloudMessageDescriptor,
} from "../cloudPresentation";

type AuthControllerError =
  | { kind: "descriptor"; descriptor: CloudMessageDescriptor }
  | { kind: "localeKey"; key: string };

export function useCloudAuthController({
  cloudApiBaseUrl,
}: {
  cloudApiBaseUrl: string | null;
}) {
  const { t } = useLocalization();
  const [signingIn, setSigningIn] = useState(() => (
    getCachedDesktopCloudAuthState()?.status === "signing-in"
  ));
  const [error, setError] = useState<AuthControllerError | null>(null);

  useEffect(() => {
    return onDesktopCloudAuthError((message, details) => {
      setSigningIn(false);
      if (isSecureStorageUnavailableError(message, details)) {
        setError({ kind: "localeKey", key: resolveSecureStorageErrorKey(message, details) });
        return;
      }
      setError({ kind: "descriptor", descriptor: cloudMessage("auth-start-failed", undefined, message) });
    });
  }, []);

  useEffect(() => {
    const syncAuthState = (state: ReturnType<typeof getCachedDesktopCloudAuthState>) => {
      if (!state) return;
      if (state.status === "signing-in") {
        setSigningIn(true);
        setError(null);
        return;
      }
      setSigningIn(false);
    };
    syncAuthState(getCachedDesktopCloudAuthState());
    return onDesktopCloudAuthStateChanged(syncAuthState);
  }, []);

  const startCloudLogin = async () => {
    setSigningIn(true);
    setError(null);
    try {
      if (supportsDesktopCloudOAuth()) {
        await startDesktopCloudOAuth(cloudApiBaseUrl);
      } else {
        openCloudApp("/login");
        setSigningIn(false);
      }
    } catch (loginError) {
      setSigningIn(false);
      if (isSecureStorageUnavailableError(loginError)) {
        setError({ kind: "localeKey", key: resolveSecureStorageErrorKey(loginError) });
        return;
      }
      setError({
        kind: "descriptor",
        descriptor: cloudMessage(
          "auth-start-failed",
          undefined,
          loginError instanceof Error ? loginError.message : undefined,
        ),
      });
    }
  };

  return {
    signingIn,
    error: error
      ? (error.kind === "localeKey" ? t(error.key) : formatCloudMessage(error.descriptor, t))
      : null,
    startSignIn: () => void startCloudLogin(),
  };
}
