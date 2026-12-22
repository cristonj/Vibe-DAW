import { requireOptionalNativeModule } from 'expo';

const native = requireOptionalNativeModule<{
  call(request: string): Promise<string>;
}>('VibeConnect');

export const available = native != null;

export async function call<T = any>(request: Record<string, unknown>): Promise<T> {
  if (!native) throw new Error('Vibe Connect is unavailable in this build.');
  const reply = JSON.parse(await native.call(JSON.stringify(request)));
  if (reply.type === 'error') throw new Error(reply.message);
  return reply as T;
}

export async function pair(code: string): Promise<void> {
  await call({ type: 'core.pair', code });
}

export async function status(): Promise<{ paired: boolean; host: string | null }> {
  const { paired, host } = await call({ type: 'core.status' });
  return { paired, host };
}

export async function unlink(): Promise<void> {
  await call({ type: 'core.unlink' });
}
