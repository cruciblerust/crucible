<?php

declare(strict_types=1);
/*
 * This file is part of Crucible.
 *
 * Copyright (c) 2026 Luciano Federico Pereira
 * Licensed under the MIT License.
 */

namespace Crucible2\Runner\PHPStan\Coverage;

use function file_get_contents;
use function is_array;
use function is_dir;
use function is_file;
use function json_decode;
use function preg_match;
use function realpath;
use function rtrim;
use function str_replace;

/**
 * The data file a configured path names, and paths written one way on
 * every system, so a file PHPStan analyses and the same file named in
 * coverage are one key on Windows too.
 */
final class Path
{
    /** The default: Crucible's cache, wherever Crucible is installed. */
    public const string AUTO = 'auto';

    /** Crucible's default cache directory, relative to the project. */
    public const string CACHE = '.crucible.cache';

    /**
     * The file the configured path names: itself, or `$name` inside it when
     * it is a directory. It need not exist yet; the analysis depends on it
     * either way, and is re-run once it appears.
     *
     * `auto` names Crucible's cache when the project has Crucible: its
     * Composer lists cruciblephp/crucible, or a `.crucible.cache` directory
     * exists. Otherwise it is off, as null is: these rules need no test
     * runner, and a project without Crucible is not told to run one.
     */
    public static function dataFile(?string $configured, string $root, string $name): ?string
    {
        if ($configured === self::AUTO) {
            if (!self::hasCrucible($root)) {
                return null;
            }

            // The cache is a directory even before Crucible creates it.
            $cache = rtrim($root, '/\\') . '/' . self::CACHE;
            $cache = realpath($cache) === false ? $cache : (string) realpath($cache);

            return self::normalise($cache . '/' . $name);
        }

        if ($configured === null || $configured === '') {
            return null;
        }

        $path = self::isAbsolute($configured) ? $configured : rtrim($root, '/\\') . '/' . $configured;
        $path = realpath($path) === false ? $path : (string) realpath($path);

        return self::normalise(is_dir($path) ? rtrim($path, '/\\') . '/' . $name : $path);
    }

    /** `/x`, `\\server\x`, `C:\x` and `C:/x` are absolute. */
    public static function isAbsolute(string $path): bool
    {
        return preg_match('~^(?:[A-Za-z]:)?[/\\\\]~', $path) === 1;
    }

    public static function normalise(string $path): string
    {
        return str_replace('\\', '/', $path);
    }

    /** Whether the project at `$root` has Crucible, read from data only: no Crucible code runs. */
    public static function hasCrucible(string $root): bool
    {
        $root = rtrim($root, '/\\');

        if (
            is_dir($root . '/' . self::CACHE)
            || is_file($root . '/crucible.md')
            || is_file($root . '/crucible.toml')
            || is_file($root . '/tests/crucible.toml')
        ) {
            return true;
        }

        $installed = $root . '/vendor/composer/installed.json';
        $decoded   = is_file($installed) ? json_decode((string) file_get_contents($installed), true) : null;
        $packages  = is_array($decoded) && is_array($decoded['packages'] ?? null) ? $decoded['packages'] : (is_array($decoded) ? $decoded : []);

        foreach ($packages as $package) {
            if (is_array($package) && in_array($package['name'] ?? null, ['cruciblephp/crucible', 'cargo-crucible'], true)) {
                return true;
            }
        }

        return false;
    }
}
