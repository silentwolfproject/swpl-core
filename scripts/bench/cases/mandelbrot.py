# Benchmark (extreme): Mandelbrot 600x600, 80 iterations, float-heavy.
width = 600
height = 600
max_iter = 80
total = 0
for py in range(height):
    y0 = py * 3.0 / height - 1.5
    for px in range(width):
        x0 = px * 3.0 / width - 2.2
        x = 0.0
        y = 0.0
        it = 0
        while x * x + y * y <= 4.0 and it < max_iter:
            xtmp = x * x - y * y + x0
            y = 2.0 * x * y + y0
            x = xtmp
            it += 1
        total += it
print(total)
