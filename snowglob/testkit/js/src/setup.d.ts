export function setup(): Promise<void>;
export function teardown(): Promise<void>;
export default function (): Promise<() => Promise<void>>;
