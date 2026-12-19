<?php

declare(strict_types=1);
/*
 * This file is part of Crucible.
 *
 * Copyright (c) 2026 Luciano Federico Pereira
 * Licensed under the MIT License.
 */

namespace Crucible2\Runner\PHPStan\Collectors;

use PhpParser\Node;
use PHPStan\Analyser\Scope;
use PHPStan\Collectors\Collector;
use PHPStan\Node\InClassMethodNode;
use Crucible2\Runner\PHPStan\Coverage\CoverageSource;

use function array_flip;
use function array_intersect_key;
use function range;

/**
 * Each method with executable lines that no test covers, by the coverage
 * the configuration names: a Clover file from any runner, which counts
 * what the runner credits to each test (`#[CoversClass]` included), or
 * Crucible's cache, which counts what each test ran. Silent where the
 * coverage cannot vouch for the file.
 * A trait's method is collected once per class that uses it, under the
 * trait's name, and reported once (MethodNotCoveredRule).
 *
 * @implements Collector<InClassMethodNode, array{string, int, string}>
 */
final readonly class MethodNotCoveredCollector implements Collector
{
    public function __construct(private CoverageSource $coverage) {}

    public function getNodeType(): string
    {
        return InClassMethodNode::class;
    }

    /**
     * @return ?array{string, int, string} the method's name, its line, and the file it is declared in
     */
    public function processNode(Node $node, Scope $scope): ?array
    {
        if ($this->coverage->file === null) {
            return null;
        }

        // A new coverage file has to re-judge the file, not replay the cached answer.
        $scope->trackFileDependency($this->coverage->file);

        $method = $node->getOriginalNode();

        if ($method->stmts === null) {
            return null;
        }

        // A trait's method is analysed in each class that uses it, but its
        // lines are the trait's file's: judged, and reported, there.
        $trait = $scope->getTraitReflection();
        $file  = $trait?->getFileName() ?? $scope->getFile();
        $lines = $this->coverage->of($file);

        if ($lines === null) {
            return null;
        }

        $within     = array_flip(range($method->getStartLine(), $method->getEndLine()));
        $executable = array_intersect_key($lines['executable'], $within);

        if ($executable === [] || array_intersect_key($lines['executed'], $within) !== []) {
            return null;
        }

        $owner = $trait ?? $node->getClassReflection();

        return [$owner->getDisplayName() . '::' . $method->name->toString(), $method->getStartLine(), $file];
    }
}
