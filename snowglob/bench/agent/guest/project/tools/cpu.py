"""Pure interpreter work; the argument scales it linearly. Prints a checksum."""
import sys

n = int(sys.argv[1])
x, seen, words = 12345, {}, []
for i in range(n):
    x = (x * 1103515245 + 12345) & 0x7FFFFFFF
    k = x % 997
    seen[k] = seen.get(k, 0) + (x >> 7)
    if not i & 15:
        words.append(str(x))
words.sort()
print(n, x, sum(seen.values()) % 1000003, words[len(words) // 2] if words else "")
