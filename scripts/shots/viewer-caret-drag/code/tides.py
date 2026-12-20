"""A made-up module: tide heights for a small harbour."""

import math

PERIOD = 12.42  # hours between high tides


class Harbour:
    def __init__(self, name, range_m, mean_m):
        self.name = name
        self.range_m = range_m
        self.mean_m = mean_m

    def height(self, hour):
        """Water height in metres, `hour` hours after a high tide."""
        swing = self.range_m / 2
        return self.mean_m + swing * math.cos(2 * math.pi * hour / PERIOD)

    def next_low(self, hour):
        """Hours until the next low tide."""
        return (PERIOD / 2 - hour) % PERIOD


def main():
    cove = Harbour("cove", 3.2, 1.8)
    for hour in range(0, 13, 3):
        print(f"{hour:>2}h  {cove.height(hour):.2f} m")
    print("next low in", round(cove.next_low(4), 1), "h")


if __name__ == "__main__":
    main()
