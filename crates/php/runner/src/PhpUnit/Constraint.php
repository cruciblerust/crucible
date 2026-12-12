<?php

declare(strict_types=1);

namespace Crucible2\Runner\PhpUnit;

use Countable;
use Crucible2\Runner\Export;

/**
 * Answers `PHPUnit\Framework\Constraint\Constraint`, the base Laravel,
 * Hallmark and others extend for their own assertions.
 *
 * A subclass overrides `matches()`, or `evaluate()` whole, and says what
 * it checks with `toString()`. A failure
 * reads "This does not hold: " and the subclass's `failureDescription()`,
 * then its `additionalFailureDescription()`.
 */
abstract class Constraint implements Countable
{
    /**
     * True or false with `$returnResult`; else null when `$other` matches,
     * and ExpectationFailedException when it does not.
     */
    public function evaluate(mixed $other, string $description = '', bool $returnResult = false): ?bool
    {
        $matches = $this->matches($other);
        if ($returnResult) {
            return $matches;
        }
        if (!$matches) {
            $this->fail($other, $description);
        }

        return null;
    }

    /** The assertions one evaluation counts as. */
    public function count(): int
    {
        return 1;
    }

    abstract public function toString(): string;

    protected function matches(mixed $other): bool
    {
        return false;
    }

    /** @param mixed $comparisonFailure what was compared, handed to the exception as it is */
    protected function fail(mixed $other, string $description, mixed $comparisonFailure = null): never
    {
        // A description may end its own sentence, as Laravel's SeeInOrder does.
        $said    = $this->failureDescription($other);
        $message = 'This does not hold: ' . $said . (preg_match('/[.!?]$/', $said) === 1 ? '' : '.');
        $more    = $this->additionalFailureDescription($other);
        if ($more !== '') {
            $message .= "\n" . $more;
        }
        if ($description !== '') {
            $message = $description . "\n" . $message;
        }

        throw new ExpectationFailedException($message, $comparisonFailure);
    }

    protected function failureDescription(mixed $other): string
    {
        return Export::value($other) . ' ' . $this->toString();
    }

    protected function additionalFailureDescription(mixed $other): string
    {
        return '';
    }
}
