import { pauseAndDiscard } from "./collection";
import * as SecureStore from "expo-secure-store";
import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { AppState } from "react-native";
import { apiOrigin, AuthError, authRequest } from "../../api";

const KEY = "sagapps.session.v1";
const ACCESS_MS = 15 * 60_000;
const REFRESH_MS = 30 * 86400_000;
type Session = { access: string; refresh: string; until: number };
type AccountSession = {
  busy: boolean;
  signedIn: boolean;
  login(email: string, password: string): Promise<void>;
  logout(): Promise<void>;
  removeSession(): Promise<void>;
  accessToken(): Promise<string | null>;
};

const Context = createContext<AccountSession | null>(null);

export function useSession() {
  const value = useContext(Context);
  if (!value) throw new Error("Missing SessionProvider");
  return value;
}

async function issue(action: "login" | "refresh", body: Record<string, string>): Promise<Session> {
  const start = Date.now();
  const pair = await authRequest(action, body);
  if (!pair) throw new AuthError(0);
  // Only the rotating credential survives process death. Keep access tokens in memory.
  try {
    await SecureStore.setItemAsync(KEY, JSON.stringify({
      origin: apiOrigin(), refresh_token: pair.refresh, expires: start + REFRESH_MS,
    }));
  } catch {
    await SecureStore.deleteItemAsync(KEY);
    throw new AuthError(0);
  }
  return { ...pair, until: start + ACCESS_MS };
}

async function restore() {
  const stored = await SecureStore.getItemAsync(KEY);
  if (!stored) return null;
  try {
    const data = JSON.parse(stored);
    if (data?.origin !== apiOrigin() || !Number.isFinite(data?.expires) ||
        data.expires <= Date.now() || typeof data.refresh_token !== "string" || !data.refresh_token) {
      throw new AuthError(401);
    }
    return await issue("refresh", { refresh_token: data.refresh_token });
  } catch (error) {
    if (error instanceof SyntaxError ||
        (error instanceof AuthError && [400, 401, 403].includes(error.status))) {
      await SecureStore.deleteItemAsync(KEY);
      return null;
    }
    throw error;
  }
}

export function SessionProvider({ children }: { children: ReactNode }) {
  const [session, setSession] = useState<Session | null>(null);
  const [busy, setBusy] = useState(false);
  // Coalesce timer, foreground and API refreshes. Replaying a token revokes its family.
  const pending = useRef<Promise<string | null> | null>(null);
  const interrupted = useRef(false);
  const refresh = useCallback(() => {
    if (pending.current) return pending.current;
    setBusy(true);
    pending.current = restore().then(async next => {
      interrupted.current = false;
      if (!next) await pauseAndDiscard().catch(() => undefined);
      setSession(next);
      return next?.access ?? null;
    }, () => {
      interrupted.current = true;
      return null;
    }).finally(() => {
      pending.current = null;
      setBusy(false);
    });
    return pending.current;
  }, []);

  useEffect(() => {
    if (apiOrigin()) void refresh();
  }, [refresh]);

  useEffect(() => {
    if ((!session && !interrupted.current) || busy) return;
    const wait = interrupted.current ? 15_000 : Math.max(0, (session?.until ?? 0) - Date.now());
    const timer = setTimeout(() => {
      if (AppState.currentState !== "background") void refresh();
    }, wait);
    const subscription = AppState.addEventListener("change", state => {
      if (state === "active" && (interrupted.current || (session && Date.now() >= session.until))) {
        void refresh();
      }
    });
    return () => {
      clearTimeout(timer);
      subscription.remove();
    };
  }, [session, busy, refresh]);

  async function login(email: string, password: string) {
    setBusy(true);
    try {
      const next = await issue("login", { email, password });
      interrupted.current = false;
      setSession(next);
    } finally {
      setBusy(false);
    }
  }

  async function removeSession() {
    interrupted.current = false;
    setSession(null);
    await Promise.all([pauseAndDiscard(), SecureStore.deleteItemAsync(KEY)]);
  }

  async function logout() {
    if (!session) return;
    setBusy(true);
    try {
      await removeSession();
    } finally {
      try {
        await authRequest("logout", { refresh_token: session.refresh });
      } finally {
        setBusy(false);
      }
    }
  }

  async function accessToken() {
    if (pending.current) return pending.current;
    if (!session || busy) return null;
    return Date.now() < session.until ? session.access : refresh();
  }

  return (
    <Context.Provider value={{ signedIn: !!session, busy, login, logout, removeSession, accessToken }}>
      {children}
    </Context.Provider>
  );
}
