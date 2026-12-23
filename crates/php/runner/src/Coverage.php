<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use RuntimeException;

/**
 * Line coverage for one runner, one driver window per test: from before its
 * setUp to after its tearDown, so hooks count for the test they run in.
 * Xdebug answers, started with unused and dead lines reported, so a file's
 * executable lines are known as well as its executed ones; pcov when Xdebug
 * is not loaded. Only files under the project root count, never vendor/: a
 * file in a declared source folder is source, any other is a file the test
 * loaded.
 *
 * At the end the runner writes what it saw to the artifact crucible named,
 * one JSON object: `tests` (id ⇒ source file ⇒ lines run), `executable`
 * (source file ⇒ every line the driver reported), `loaded` (id ⇒ other
 * project files it ran) and `hashes` (each file named ⇒ SHA-256 of its bytes
 * as read). Paths are relative to the root.
 */
final class Coverage
{
    /** @var array<string, array<string, list<int>>> */
    private array $tests = [];

    /** @var array<string, array<int, true>> */
    private array $executable = [];

    /** @var array<string, list<string>> */
    private array $loaded = [];

    /** @var array<string, int> each file's count of lines, read once */
    private array $length = [];

    private readonly string $driver;

    /** @param list<string> $source the declared source folders, relative to the root */
    public function __construct(private readonly string $root, private readonly array $source, private readonly string $artifact)
    {
        $this->driver = match (true) {
            extension_loaded('xdebug') && in_array('coverage', explode(',', (string) ini_get('xdebug.mode')), true) => 'xdebug',
            function_exists('pcov\start') => 'pcov',
            default => throw new RuntimeException('coverage needs Xdebug in coverage mode or pcov, and this php loads neither'),
        };
    }

    public function start(): void
    {
        if ($this->driver === 'xdebug') {
            xdebug_start_code_coverage(XDEBUG_CC_UNUSED | XDEBUG_CC_DEAD_CODE);
        } else {
            \pcov\clear();
            \pcov\start();
        }
    }

    public function stop(string $id): void
    {
        if ($this->driver === 'xdebug') {
            $lines = xdebug_get_code_coverage();
            xdebug_stop_code_coverage(true);
        } else {
            \pcov\stop();
            $lines = \pcov\collect(\pcov\all);
        }

        foreach ($lines as $path => $byLine) {
            $file = $this->relative((string) $path);
            if ($file === null) {
                continue;
            }
            $ran = [];
            if ($this->isSource($file)) {
                // Loaded, even when nothing in it compiles to a line of its own.
                $this->executable[$file] ??= [];
            }
            // Xdebug reports a file's own return one line past its end, run whenever the file
            // loads: no line of the file, so never counted.
            $this->length[$file] ??= count(file($this->root . '/' . $file) ?: []);
            foreach ($byLine as $line => $value) {
                if ($line > $this->length[$file]) {
                    continue;
                }
                if ($value > 0) {
                    $ran[] = (int) $line;
                }
                if ($this->isSource($file) && $value !== -2) {
                    $this->executable[$file][(int) $line] = true;
                }
            }
            // A file counts for a test only when a line of it ran: every loaded file reports its
            // unrun lines in every window.
            if ($ran === []) {
                continue;
            }
            if ($this->isSource($file)) {
                $this->tests[$id][$file] = array_values(array_unique([
                    ...($this->tests[$id][$file] ?? []),
                    ...$ran,
                ]));
                sort($this->tests[$id][$file]);
            } else {
                if (!in_array($file, $this->loaded[$id] ?? [], true)) {
                    $this->loaded[$id][] = $file;
                }
            }
        }
    }

    /** Writes the artifact beside its place and renames it there, so crucible never reads half of one. */
    public function write(): void
    {
        $executable = [];
        foreach ($this->executable as $file => $lines) {
            $numbers = array_keys($lines);
            sort($numbers);
            $executable[$file] = $numbers;
        }
        $hashes = [];
        foreach ([...array_keys($executable), ...array_merge([], ...array_values($this->loaded))] as $file) {
            $hashes[$file] ??= (string) hash_file('sha256', $this->root . '/' . $file);
        }
        $json = json_encode([
            'tests'      => $this->tests === [] ? (object) [] : $this->tests,
            'executable' => $executable === [] ? (object) [] : $executable,
            'loaded'     => $this->loaded === [] ? (object) [] : $this->loaded,
            'hashes'     => $hashes === [] ? (object) [] : $hashes,
        ], JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES);
        $partial = $this->artifact . '.partial';
        if (file_put_contents($partial, $json) === false || !rename($partial, $this->artifact)) {
            throw new RuntimeException("cannot write the coverage to {$this->artifact}");
        }
    }

    private function relative(string $path): ?string
    {
        // `/` between folders on every system: the driver names a file with Windows' `\`.
        $path = str_replace('\\', '/', $path);
        $root = str_replace('\\', '/', $this->root);
        if (!str_starts_with($path, $root . '/')) {
            return null;
        }
        $file = substr($path, strlen($root) + 1);

        return str_starts_with($file, 'vendor/') ? null : $file;
    }

    private function isSource(string $file): bool
    {
        foreach ($this->source as $folder) {
            if (str_starts_with($file, rtrim($folder, '/') . '/')) {
                return true;
            }
        }

        return false;
    }
}
