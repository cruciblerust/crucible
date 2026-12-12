<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use DateTimeImmutable;
use DateTimeZone;
use LogicException;

/**
 * Writes the event stream: one JSON object per line, the envelope the rules
 * name first (ver, event, ts, seq), then the event's own fields. The rules
 * come from the rules.json crucible itself is built with, so both sides
 * write the same stream.
 */
final class Events
{
    private int $seq = 0;

    private readonly int $version;

    /** @var list<string> */
    private readonly array $names;

    /** @var list<string> */
    private readonly array $envelope;

    /**
     * @param resource             $out
     * @param array<string, mixed> $rules rules.json, decoded
     */
    public function __construct(private $out, array $rules)
    {
        $this->version  = $rules['events']['version'];
        $this->names    = $rules['events']['names'];
        $this->envelope = $rules['events']['envelope'];
    }

    /** @param array<string, mixed> $payload */
    public function emit(string $event, array $payload = []): void
    {
        if (!in_array($event, $this->names, true)) {
            throw new LogicException("`{$event}` is no event the rules name");
        }
        foreach ($this->envelope as $field) {
            if (array_key_exists($field, $payload)) {
                throw new LogicException("`{$field}` is an envelope field, not a payload one");
            }
        }

        $this->seq++;
        $line = [
            'ver'   => $this->version,
            'event' => $event,
            'ts'    => (new DateTimeImmutable('now', new DateTimeZone('UTC')))->format('Y-m-d\TH:i:s.uP'),
            'seq'   => $this->seq,
        ] + $payload;

        fwrite($this->out, json_encode($line, JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_INVALID_UTF8_SUBSTITUTE | JSON_PRESERVE_ZERO_FRACTION) . "\n");
        fflush($this->out);
    }
}
