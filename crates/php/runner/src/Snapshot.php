<?php

declare(strict_types=1);

namespace Crucible2\Runner;

/**
 * File and inline snapshots for the PHP side, in the same simple store shape
 * the JavaScript runner uses (`__snapshots__/<file>.snap`). A missing snapshot
 * is recorded and passes; a mismatch fails unless CRUCIBLE_UPDATE_SNAPSHOTS=1.
 */
final class Snapshot
{
    private static ?string $path = null;

    /** @var array<string, string> */
    private static array $entries = [];

    /** @var array<string, true> The keys this run recorded or updated. */
    private static array $written = [];

    /** @var array<string, int> */
    private static array $counters = [];

    private static bool $dirty = false;

    public static string $test = '';

    public static function begin(string $file): void
    {
        $dir = dirname($file);
        $name = basename($file);
        self::$path = $dir . '/__snapshots__/' . $name . '.snap';
        self::$entries = [];
        self::$written = [];
        self::$counters = [];
        self::$dirty = false;
        self::$test = '';
        if (is_file(self::$path)) {
            self::$entries = self::parse((string) file_get_contents(self::$path));
        }
    }

    public static function test(string $test): void
    {
        self::$test = $test;
    }

    /**
     * Writes what this run recorded into the file as it is now, under a lock on the file: a
     * run of the same file in another process that saved since `begin` keeps its entries.
     */
    public static function finish(): void
    {
        if (!self::$dirty || self::$path === null) {
            return;
        }
        $dir = dirname(self::$path);
        if (!is_dir($dir) && !mkdir($dir, 0o755, true) && !is_dir($dir)) {
            return;
        }
        $handle = fopen(self::$path, 'c+');
        if ($handle === false) {
            return;
        }
        try {
            flock($handle, LOCK_EX);
            $current = self::parse((string) stream_get_contents($handle));
            foreach (self::$written as $key => $_) {
                $current[$key] = self::$entries[$key];
            }
            $lines = ['// Crucible Snapshot v1', ''];
            foreach ($current as $key => $value) {
                $lines[] = 'exports[' . json_encode($key) . '] = ' . json_encode($value) . ';';
            }
            ftruncate($handle, 0);
            rewind($handle);
            fwrite($handle, implode("\n", $lines) . "\n");
            fflush($handle);
            flock($handle, LOCK_UN);
        } finally {
            fclose($handle);
        }
        self::$entries = $current;
        self::$written = [];
        self::$dirty = false;
    }

    /** @return array<string, string> */
    private static function parse(string $text): array
    {
        $entries = [];
        foreach (explode("\n", $text) as $line) {
            if (preg_match('/^exports\[("(?:\\\\.|[^"\\\\])*")\] = ("(?:\\\\.|[^"\\\\])*");$/', $line, $m) === 1) {
                $entries[json_decode($m[1], true)] = json_decode($m[2], true);
            }
        }

        return $entries;
    }

    public static function match(mixed $value, ?string $name = null): void
    {
        Assertions::$count++;
        $serialized = self::serialize($value);
        $key = self::nextKey($name);
        $update = getenv('CRUCIBLE_UPDATE_SNAPSHOTS') === '1';
        if ($update || !array_key_exists($key, self::$entries)) {
            self::$entries[$key] = $serialized;
            self::$written[$key] = true;
            self::$dirty = true;
            return;
        }
        if (self::$entries[$key] !== $serialized) {
            throw new AssertionFailed(
                "Expected the value to match snapshot {$key}.\nSnapshot: " . self::$entries[$key] . "\nReceived: {$serialized}",
            );
        }
    }

    public static function inline(mixed $value, ?string $expected = null): void
    {
        Assertions::$count++;
        $serialized = self::serialize($value);
        if ($expected === null) {
            throw new AssertionFailed("Inline snapshot needs an expected value; received {$serialized}");
        }
        if (trim($expected) !== trim($serialized)) {
            throw new AssertionFailed("Expected the value to match inline snapshot.\nExpected: {$expected}\nReceived: {$serialized}");
        }
    }

    private static function nextKey(?string $name): string
    {
        $base = $name ?? (self::$test === '' ? 'default' : self::$test);
        $n = (self::$counters[$base] ?? 0) + 1;
        self::$counters[$base] = $n;
        return $base . ' ' . $n;
    }

    public static function serialize(mixed $value): string
    {
        if (is_string($value)) {
            return $value;
        }
        $json = json_encode($value, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRETTY_PRINT);
        return $json === false ? Export::value($value) : $json;
    }
}
