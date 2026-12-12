# Benchmark: 160x160 matrix multiply, i-k-j order (4.1M inner ops).
n = 160
a = [[(i * 7 + j * 3) % 13 - 6 for j in range(n)] for i in range(n)]
b = [[(i * 5 + j * 11) % 17 - 8 for j in range(n)] for i in range(n)]
c = [[0] * n for _ in range(n)]
for i in range(n):
    ai = a[i]
    ci = c[i]
    for k in range(n):
        aik = ai[k]
        bk = b[k]
        for j in range(n):
            ci[j] += aik * bk[j]
print(sum(sum(row) for row in c))
