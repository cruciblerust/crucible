<?php

declare(strict_types=1);
/*
 * This file is part of Crucible.
 *
 * Copyright (c) 2026 Luciano Federico Pereira
 * Licensed under the MIT License.
 */

namespace Crucible2\Runner\PHPStan\Coverage;

use DOMDocument;

use function file_get_contents;
use function filemtime;
use function hash_file;
use function is_array;
use function is_file;
use function is_int;
use function is_string;
use function json_decode;
use function rtrim;
use function str_ends_with;

/**
 * Which lines of a file a test run executed, read from Crucible's cache
 * (`coverage-lines.json`, version 2, spec/cache-formats.md) or from a
 * Clover XML file any runner writes. A file whose lines may have moved
 * since is not answered for: by its hash in Crucible's map, by its time
 * against a Clover file's, which records no hash. Paths are compared
 * with forward slashes, the way Crucible writes them on every system.
 */
final class CoverageSource
{
    /** @var array<string, array{executable: array<int, true>, executed: array<int, true>}>|null */
    private ?array $files = null;

    private Status $status = Status::Off;

    /** Files the coverage describes that changed since it was written. */
    private int $stale = 0;

    /** The file the coverage was read from, the one the analysis depends on. */
    public readonly ?string $file;

    /** @param string $root the project's root, PHPStan's working directory */
    public function __construct(?string $path, public readonly string $root)
    {
        $this->file = Path::dataFile($path, $root, 'coverage-lines.json');
    }

    /**
     * @return ?array{executable: array<int, true>, executed: array<int, true>} null when this coverage cannot vouch for the file
     */
    public function of(string $absoluteFile): ?array
    {
        return $this->files()[Path::normalise($absoluteFile)] ?? null;
    }

    /** What this coverage can vouch for: off, missing, unreadable, or ready. */
    public function status(): Status
    {
        $this->files();

        return $this->status;
    }

    /** How many files the coverage describes changed since it was written, so are not judged. */
    public function staleFiles(): int
    {
        $this->files();

        return $this->stale;
    }

    /**
     * @return array<string, array{executable: array<int, true>, executed: array<int, true>}>
     */
    private function files(): array
    {
        if ($this->files !== null) {
            return $this->files;
        }

        $this->files = [];

        if ($this->file === null) {
            return $this->files;
        }

        if (!is_file($this->file)) {
            $this->status = Status::Missing;

            return $this->files;
        }

        $files = str_ends_with($this->file, '.json') ? $this->crucible($this->file) : $this->clover($this->file);

        $this->status = $files === null ? Status::Unreadable : Status::Ready;
        $this->files  = $files ?? [];

        return $this->files;
    }

    /**
     * @return ?array<string, array{executable: array<int, true>, executed: array<int, true>}> null when it is not version 2
     */
    private function crucible(string $file): ?array
    {
        $decoded = json_decode((string) file_get_contents($file), true);

        if (!is_array($decoded) || ($decoded['version'] ?? null) !== 2) {
            return null;
        }

        $root   = rtrim(Path::normalise($this->root), '/') . '/';
        $hashes = is_array($decoded['hashes'] ?? null) ? $decoded['hashes'] : [];
        $files  = [];

        foreach (is_array($decoded['executable'] ?? null) ? $decoded['executable'] : [] as $relative => $lines) {
            $absolute = $root . $relative;

            if (!is_string($relative) || !is_array($lines) || !is_string($hashes[$relative] ?? null) || !is_file($absolute)) {
                continue;
            }

            if (hash_file('sha256', $absolute) !== $hashes[$relative]) {
                $this->stale++;

                continue;
            }

            $files[Path::normalise($absolute)] = ['executable' => $this->set($lines), 'executed' => []];
        }

        foreach (is_array($decoded['tests'] ?? null) ? $decoded['tests'] : [] as $executedFiles) {
            foreach (is_array($executedFiles) ? $executedFiles : [] as $relative => $lines) {
                if (is_string($relative) && isset($files[Path::normalise($root . $relative)]) && is_array($lines)) {
                    $files[Path::normalise($root . $relative)]['executed'] += $this->set($lines);
                }
            }
        }

        return $files;
    }

    /**
     * @return ?array<string, array{executable: array<int, true>, executed: array<int, true>}> null when it is not XML
     */
    private function clover(string $file): ?array
    {
        $document = new DOMDocument();

        if (@$document->load($file) === false) {
            return null;
        }

        $written = (int) filemtime($file);
        $files   = [];

        foreach ($document->getElementsByTagName('file') as $element) {
            $name = $element->getAttribute('name');

            if ($name === '' || !is_file($name)) {
                continue;
            }

            if ((int) filemtime($name) > $written) {
                $this->stale++;

                continue;
            }

            $entry = ['executable' => [], 'executed' => []];

            foreach ($element->getElementsByTagName('line') as $line) {
                if ($line->getAttribute('type') !== 'stmt') {
                    continue;
                }

                $number                       = (int) $line->getAttribute('num');
                $entry['executable'][$number] = true;

                if ((int) $line->getAttribute('count') > 0) {
                    $entry['executed'][$number] = true;
                }
            }

            $files[Path::normalise($name)] = $entry;
        }

        return $files;
    }

    /**
     * @param array<mixed> $lines
     *
     * @return array<int, true>
     */
    private function set(array $lines): array
    {
        $set = [];

        foreach ($lines as $line) {
            if (is_int($line)) {
                $set[$line] = true;
            }
        }

        return $set;
    }
}
