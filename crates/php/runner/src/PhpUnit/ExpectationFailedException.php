<?php

declare(strict_types=1);

namespace Crucible2\Runner\PhpUnit;

use Throwable;

/**
 * Answers `PHPUnit\Framework\ExpectationFailedException`, what every
 * assertion here throws. Laravel catches it to add the last response's
 * context, writing the message through PHP's own `message` property, so the
 * message lives nowhere else.
 */
final class ExpectationFailedException extends AssertionFailedError
{
    /** @param mixed $comparisonFailure what a constraint compared, kept as given */
    public function __construct(string $message, private readonly mixed $comparisonFailure = null, ?Throwable $previous = null)
    {
        parent::__construct($message, 0, $previous);
    }

    public function getComparisonFailure(): mixed
    {
        return $this->comparisonFailure;
    }
}
