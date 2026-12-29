type Class = new (...args: any[]) => any;
/** A database for each test file, on top of another environment such as jest-environment-jsdom. */
export function withFork<T extends Class>(Base: T): T;
declare const ForkEnvironment: Class;
export default ForkEnvironment;
