<?php

declare(strict_types=1);

namespace Crucible2\Runner\Observe;

use Closure;

/**
 * PHP's `file://` wrapper, but an include of a project source file is served
 * its rewrite (Probes) under the file's own path, so `__FILE__`, `__DIR__`,
 * `getFileName()` and `require_once` see the original. Every other use of a
 * path goes to PHP's own wrapper. Installed only while a class autoloads
 * (Run), so nothing else the run does passes through it.
 */
final class Files
{
    private const int OPEN_FOR_INCLUDE = 128;

    /** @var ?Closure(string): ?string the rewrite of a path, or null to read it as it is */
    private static ?Closure $rewrite = null;

    /** @var resource|null */
    public $context;

    /** @var resource|null */
    private $handle;

    /** @var resource|null */
    private $directory;

    private ?string $served = null;

    private int $position = 0;

    /** @param Closure(string): ?string $rewrite */
    public static function install(Closure $rewrite): void
    {
        self::$rewrite = $rewrite;
        stream_wrapper_unregister('file');
        stream_wrapper_register('file', self::class);
    }

    public static function uninstall(): void
    {
        self::$rewrite = null;
        @stream_wrapper_restore('file');
    }

    /**
     * @template T
     *
     * @param Closure(): T $call
     *
     * @return T
     */
    private static function native(Closure $call): mixed
    {
        stream_wrapper_restore('file');
        try {
            return $call();
        } finally {
            stream_wrapper_unregister('file');
            stream_wrapper_register('file', self::class);
        }
    }

    public function stream_open(string $path, string $mode, int $options): bool
    {
        if (($options & self::OPEN_FOR_INCLUDE) !== 0 && self::$rewrite !== null) {
            $rewrite = self::$rewrite;
            $this->served = self::native(static fn (): ?string => $rewrite($path));
            if ($this->served !== null) {
                return true;
            }
        }
        $usePath = ($options & STREAM_USE_PATH) !== 0;
        $context = $this->context;
        $handle  = self::native(static fn () => $context === null ? @fopen($path, $mode, $usePath) : @fopen($path, $mode, $usePath, $context));
        if (!is_resource($handle)) {
            return false;
        }
        $this->handle = $handle;

        return true;
    }

    public function stream_read(int $count): string|false
    {
        if ($this->served !== null) {
            $chunk = substr($this->served, $this->position, $count);
            $this->position += strlen($chunk);

            return $chunk;
        }

        return $this->handle === null || $count < 1 ? false : fread($this->handle, $count);
    }

    public function stream_write(string $data): int|false
    {
        return $this->handle === null ? false : fwrite($this->handle, $data);
    }

    public function stream_eof(): bool
    {
        return $this->served !== null ? $this->position >= strlen($this->served) : ($this->handle === null || feof($this->handle));
    }

    public function stream_tell(): int|false
    {
        return $this->served !== null ? $this->position : ($this->handle === null ? false : ftell($this->handle));
    }

    public function stream_seek(int $offset, int $whence = SEEK_SET): bool
    {
        if ($this->served === null) {
            return $this->handle !== null && fseek($this->handle, $offset, $whence) === 0;
        }
        $this->position = match ($whence) {
            SEEK_CUR => $this->position + $offset,
            SEEK_END => strlen($this->served) + $offset,
            default  => $offset,
        };

        return true;
    }

    public function stream_flush(): bool
    {
        return $this->handle === null || fflush($this->handle);
    }

    public function stream_close(): void
    {
        if ($this->handle !== null) {
            fclose($this->handle);
            $this->handle = null;
        }
    }

    /** @return array<int|string, int>|false */
    public function stream_stat(): array|false
    {
        if ($this->served !== null) {
            return ['size' => strlen($this->served), 7 => strlen($this->served)];
        }

        return $this->handle === null ? false : fstat($this->handle);
    }

    public function stream_lock(int $operation): bool
    {
        // PHP asks with 0 whether the stream can be locked at all.
        if ($operation === 0) {
            return $this->handle !== null;
        }

        return $this->handle !== null && $operation > 0 && flock($this->handle, $operation);
    }

    public function stream_truncate(int $size): bool
    {
        return $this->handle !== null && $size >= 0 && ftruncate($this->handle, $size);
    }

    public function stream_set_option(int $option, int $arg1, ?int $arg2): bool
    {
        if ($this->handle === null) {
            return false;
        }

        return match ($option) {
            STREAM_OPTION_BLOCKING     => stream_set_blocking($this->handle, $arg1 !== 0),
            STREAM_OPTION_READ_TIMEOUT => stream_set_timeout($this->handle, $arg1, (int) $arg2),
            STREAM_OPTION_WRITE_BUFFER => stream_set_write_buffer($this->handle, (int) $arg2) === 0,
            default                    => false,
        };
    }

    public function stream_metadata(string $path, int $option, mixed $value): bool
    {
        return self::native(static fn (): bool => match (true) {
            $option === STREAM_META_TOUCH                                                => is_array($value) ? touch($path, $value[0] ?? null, $value[1] ?? null) : touch($path),
            $option === STREAM_META_OWNER_NAME || $option === STREAM_META_OWNER         => chown($path, $value),
            $option === STREAM_META_GROUP_NAME || $option === STREAM_META_GROUP         => chgrp($path, $value),
            $option === STREAM_META_ACCESS                                              => chmod($path, $value),
            default                                                                     => false,
        });
    }

    /** @return array<int|string, int>|false */
    public function url_stat(string $path, int $flags): array|false
    {
        return self::native(static function () use ($path, $flags): array|false {
            if (($flags & STREAM_URL_STAT_QUIET) !== 0 && !file_exists($path) && !is_link($path)) {
                return false;
            }

            return ($flags & STREAM_URL_STAT_LINK) !== 0 ? @lstat($path) : @stat($path);
        });
    }

    public function unlink(string $path): bool
    {
        return self::native(static fn (): bool => @unlink($path));
    }

    public function rename(string $from, string $to): bool
    {
        return self::native(static fn (): bool => @rename($from, $to));
    }

    public function mkdir(string $path, int $mode, int $options): bool
    {
        return self::native(static fn (): bool => @mkdir($path, $mode, ($options & STREAM_MKDIR_RECURSIVE) !== 0));
    }

    public function rmdir(string $path): bool
    {
        return self::native(static fn (): bool => @rmdir($path));
    }

    public function dir_opendir(string $path): bool
    {
        $directory = self::native(static fn () => @opendir($path));
        if (!is_resource($directory)) {
            return false;
        }
        $this->directory = $directory;

        return true;
    }

    public function dir_readdir(): string|false
    {
        return $this->directory === null ? false : readdir($this->directory);
    }

    public function dir_rewinddir(): bool
    {
        if ($this->directory === null) {
            return false;
        }
        rewinddir($this->directory);

        return true;
    }

    public function dir_closedir(): bool
    {
        if ($this->directory !== null) {
            closedir($this->directory);
            $this->directory = null;
        }

        return true;
    }
}
