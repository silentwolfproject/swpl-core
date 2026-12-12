# Benchmark: naive recursive fib(30) — call overhead + recursion.
import sys
sys.setrecursionlimit(10000)

def fib(n):
    if n < 2:
        return n
    return fib(n - 1) + fib(n - 2)

print(fib(30))
