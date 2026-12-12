# Benchmark: naive prime sieve up to 2,000,000 (marking loops).
limit = 2000000
is_prime = [1] * (limit + 1)
is_prime[0] = 0
is_prime[1] = 0
p = 2
while p * p <= limit:
    if is_prime[p]:
        m = p * p
        while m <= limit:
            is_prime[m] = 0
            m += p
    p += 1
print(sum(is_prime))
