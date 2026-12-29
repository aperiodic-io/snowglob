import { PrismaPg } from "@prisma/adapter-pg";
import { PrismaClient } from "../generated/client.js";

export const connect = (url: string) => new PrismaClient({ adapter: new PrismaPg({ connectionString: url }) });

// As applications usually do it: one client, made when the module is loaded.
export const prisma = connect(process.env.DATABASE_URL!);
