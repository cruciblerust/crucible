<?php

declare(strict_types=1);

namespace Crucible2\Runner\PhpUnit;

use RuntimeException;

/**
 * Answers `SebastianBergmann\Comparator\ComparisonFailure`: what a
 * constraint compared, which Laravel's ArraySubset builds and hands to
 * `fail()`. ExpectationFailedException keeps it.
 */
final class ComparisonFailure extends RuntimeException
{
    public function __construct(
        private readonly mixed $expected,
        private readonly mixed $actual,
        private readonly string $expectedAsString,
        private readonly string $actualAsString,
        string $message = '',
    ) {
        parent::__construct($message);
    }
}
