<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Closure;
use RuntimeException;

/**
 * Run-scoped single-flight memoization shared across parallel PHP workers:
 * the first worker computes a key while others wait on its lock and read the
 * serialized result. Files live in CRUCIBLE_MEMO_DIR (created by the CLI per
 * run); without one, a per-process temporary folder is used.
 */
final class Memo
{
    private static function dir(): string
    {
        $dir = getenv('CRUCIBLE_MEMO_DIR');
        if (!is_string($dir) || $dir === '') {
            $dir = sys_get_temp_dir() . '/crucible-memo-' . getmypid();
        }
        if (!is_dir($dir) && !@mkdir($dir, 0o777, true) && !is_dir($dir)) {
            throw new RuntimeException("cannot create the memo folder {$dir}");
        }

        return rtrim(str_replace('\\', '/', $dir), '/');
    }

    /** @param Closure(): mixed $compute */
    public static function remember(string $key, Closure $compute): mixed
    {
        $dir  = self::dir();
        $hash = hash('sha256', $key);
        $file = "{$dir}/{$hash}.cache";
        $lock = @fopen("{$dir}/{$hash}.lock", 'c');
        if ($lock === false) {
            throw new RuntimeException("cannot open the memo lock for {$key}");
        }
        try {
            // Fast path: a finished value needs no lock.
            if (($cached = self::read($file)) !== null) {
                return $cached['value'];
            }
            if (!flock($lock, LOCK_EX)) {
                throw new RuntimeException("cannot lock the memo key for {$key}");
            }
            try {
                // Another worker may have written it while this one waited.
                if (($cached = self::read($file)) !== null) {
                    return $cached['value'];
                }
                $value = $compute();
                $tmp   = "{$file}." . getmypid() . '.' . bin2hex(random_bytes(4)) . '.tmp';
                $json  = serialize(['value' => $value]);
                if (@file_put_contents($tmp, $json) === false || !@rename($tmp, $file)) {
                    @unlink($tmp);
                    throw new RuntimeException("cannot write the memo value for {$key}");
                }

                return $value;
            } finally {
                flock($lock, LOCK_UN);
            }
        } finally {
            fclose($lock);
        }
    }

    /** @return ?array{value: mixed} */
    private static function read(string $file): ?array
    {
        if (!is_file($file)) {
            return null;
        }
        $raw = @file_get_contents($file);
        if ($raw === false || $raw === '') {
            return null;
        }
        $value = @unserialize($raw, ['allowed_classes' => true]);
        if (!is_array($value) || !array_key_exists('value', $value)) {
            return null;
        }

        return $value;
    }
}
