import { useFocusEffect } from "expo-router";
import { useCallback, useEffect, useRef, useState } from "react";
import { apiOrigin } from "../../api";
import { bindCollection, loadMember, type Member } from "../identity/collection";
import { ensureInstallation } from "../identity/installation";
import { useSession } from "../identity/Session";
import type { QueueScope } from "./queue";

type MeasurementAccess = { scope: QueueScope; member: Member; installationId: string | null };

let recent: MeasurementAccess | null = null;
let generation = 0;
bindCollection({
  stop() { recent = null; generation++; },
  discard() {},
});

export function useMeasurementAccess(install: boolean) {
  const { signedIn, accessToken } = useSession();
  const token = useRef(accessToken);
  useEffect(() => { token.current = accessToken; }, [accessToken]);
  const [access, setAccess] = useState<MeasurementAccess | null>(() =>
    signedIn && recent?.scope.origin === apiOrigin() ? recent : null);
  const [failed, setFailed] = useState(false);
  const current = useRef<AbortController | null>(null);
  useEffect(() => bindCollection({
    stop() {
      current.current?.abort();
      setAccess(null);
      setFailed(true);
    },
    discard() {},
  }), []);

  const reload = useCallback(async () => {
    current.current?.abort();
    const controller = new AbortController();
    current.current = controller;
    const origin = apiOrigin();
    if (!signedIn || !origin) {
      setAccess(null);
      return;
    }
    setFailed(false);
    const started = generation;
    try {
      const bearer = await token.current();
      if (!bearer) throw new Error("Session unavailable");
      if (controller.signal.aborted) return;
      const member = await loadMember(bearer);
      if (controller.signal.aborted) return;
      let installationId = null;
      if (member.enrolled && member.consent.manual) {
        const previous = recent;
        installationId = install ? await ensureInstallation(member.id, bearer) :
          (previous && previous.scope.origin === origin && previous.scope.account === member.id ? previous.installationId : null);
      }
      if (!controller.signal.aborted && started === generation) {
        recent = { scope: { origin, account: member.id }, member, installationId };
        setAccess(recent);
      }
    } catch {
      if (!controller.signal.aborted) setFailed(true);
    }
  }, [install, signedIn]);

  useFocusEffect(useCallback(() => {
    void reload();
    return () => { current.current?.abort(); };
  }, [reload]));

  return { access: signedIn ? access : null, signedIn, accessToken, failed, reload };
}
